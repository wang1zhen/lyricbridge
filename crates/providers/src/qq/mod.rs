//! QQ Music (QQ 音乐). Port of `QQMusicNativeApi` / `QQMusicApi`.

pub mod qrc;

use std::sync::LazyLock;

use async_trait::async_trait;
use lyricbridge_core::login::qq_uin;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use regex::Regex;
use serde_json::{Value, json};

use crate::util::{Json, names, parse_json, random_digits, text};

const REFERER: &str = "https://c.y.qq.com/";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/63.0.3239.132 Safari/537.36";
const MUSICU: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const NEED_LOGIN_CODE: i64 = 2001;

pub struct QqMusic {
    descriptor: ProviderDescriptor,
    default_cookie: String,
}

impl Default for QqMusic {
    fn default() -> Self {
        Self::new()
    }
}

impl QqMusic {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::QQ,
                name_key: "Enum.SearchSourceEnum.QQ_MUSIC",
                name: "QQ Music",
                website: Some("https://y.qq.com/"),
                song_page_template: "https://y.qq.com/n/ryqq/songDetail/{id}",
                link: LinkSpec {
                    host: "qq.com",
                    keywords: &[
                        (SearchKind::Song, "songDetail/"),
                        (SearchKind::Album, "albumDetail/"),
                        (SearchKind::Playlist, "playlist/"),
                    ],
                    id_rule: IdRule::Alphanumeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: true,
                    verbatim: true,
                    translation: true,
                    transliteration: true,
                    isrc: false,
                },
                auth: AuthKind::Cookie {
                    required_keys: &[
                        &["uin", "wxuin", "qqmusic_uin"],
                        &["qm_keyst", "qqmusic_key"],
                    ],
                },
            },
            default_cookie: format!("NMTID={}", uuid::Uuid::new_v4()),
        }
    }

    fn cookie(&self, cx: &RequestCx) -> String {
        cx.cookie()
            .map(str::to_owned)
            .unwrap_or_else(|| self.default_cookie.clone())
    }

    async fn post_form(&self, cx: &RequestCx, url: &str, form: &[(&str, &str)]) -> Result<String> {
        let resp = cx
            .http
            .post(url)
            .header("Referer", REFERER)
            .header("User-Agent", USER_AGENT)
            .header("Cookie", self.cookie(cx))
            .form(form)
            .send()
            .await?;
        text(resp).await
    }

    async fn post_json(&self, cx: &RequestCx, url: &str, body: &Value) -> Result<Value> {
        let resp = cx
            .http
            .post(url)
            .header("Referer", REFERER)
            .header("User-Agent", USER_AGENT)
            .header("Cookie", self.cookie(cx))
            .json(body)
            .send()
            .await?;
        parse_json(&text(resp).await?)
    }

    /// Search suggestions (`smartbox_new.fcg`): a handful of songs or albums, no sign-in needed.
    async fn smartbox(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<Vec<SearchItem>> {
        let resp = cx
            .http
            .get("https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg")
            .header("Referer", "https://y.qq.com/")
            .query(&[("key", keyword), ("format", "json")])
            .send()
            .await?;
        let v = parse_json(&text(resp).await?)?;
        Ok(parse_smartbox(v.o("data"), kind))
    }

    async fn song_info(&self, cx: &RequestCx, id: &str) -> Result<Value> {
        const CALLBACK: &str = "getOneSongInfoCallback";
        let key = if id.chars().all(|c| c.is_ascii_digit()) {
            "songid"
        } else {
            "songmid"
        };
        let body = self
            .post_form(
                cx,
                "https://c.y.qq.com/v8/fcg-bin/fcg_play_single_song.fcg",
                &[
                    (key, id),
                    ("tpl", "yqq_song_detail"),
                    ("format", "jsonp"),
                    ("callback", CALLBACK),
                    ("g_tk", "5381"),
                    ("jsonpCallback", CALLBACK),
                    ("loginUin", "0"),
                    ("hostUin", "0"),
                    ("outCharset", "utf8"),
                    ("notice", "0"),
                    ("platform", "yqq"),
                    ("needNewCode", "0"),
                ],
            )
            .await?;
        let json = strip_jsonp(&body, CALLBACK).ok_or(Error::SongNotExist)?;
        let v = parse_json(json)?;
        let first = v.arr("data").first().cloned().unwrap_or(Value::Null);
        if v.i("code") != 0 || first.is_null() {
            return Err(Error::SongNotExist);
        }
        Ok(first)
    }
}

fn strip_jsonp<'a>(body: &'a str, callback: &str) -> Option<&'a str> {
    let body = body.trim();
    let rest = body
        .strip_prefix(callback)?
        .trim_start()
        .strip_prefix('(')?;
    Some(rest.strip_suffix(')').unwrap_or(rest))
}

fn cover_url(pmid: &str) -> String {
    if pmid.trim().is_empty() {
        String::new()
    } else {
        format!("https://y.qq.com/music/photo_new/T002R800x800M000{pmid}.jpg")
    }
}

fn to_song(v: &Value) -> Song {
    let title = v.s("title");
    Song {
        provider: ProviderId::QQ,
        id: v.s("id"),
        display_id: v.s("mid"),
        // #212: QQ uses `title` as the song name.
        name: if title.is_empty() { v.s("name") } else { title },
        artists: names(v.arr("singer")),
        album: v.o("album").s("name"),
        cover_url: cover_url(&v.o("album").s("pmid")),
        duration_ms: v.i("interval") * 1000,
        publish_date: v.s("time_public"),
        isrc: None,
    }
}

static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

/// Removes search highlighting (`<em>…</em>`) and decodes HTML entities.
pub fn clean(s: &str) -> String {
    html_escape::decode_html_entities(&TAG_RE.replace_all(s, ""))
        .trim()
        .to_owned()
}

fn clean_names(v: &[Value]) -> Vec<String> {
    v.iter()
        .map(|x| clean(&x.s("name")))
        .filter(|n| !n.is_empty())
        .collect()
}

/// Leading number of a text such as `223首  包含…`.
fn leading_number(s: &str) -> i64 {
    s.trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// Converts the `data` of a `smartbox_new.fcg` response (songs and albums only).
pub fn parse_smartbox(data: &Value, kind: SearchKind) -> Vec<SearchItem> {
    let split = |s: String| -> Vec<String> {
        clean(&s)
            .split(['/', '、'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
            .collect()
    };
    match kind {
        SearchKind::Song => data
            .o("song")
            .arr("itemlist")
            .iter()
            .filter(|x| !x.s("mid").is_empty())
            .map(|x| SearchItem::Song {
                display_id: x.s("mid"),
                title: clean(&x.s("name")),
                artists: split(x.s("singer")),
                album: String::new(),
                duration_ms: 0,
            })
            .collect(),
        SearchKind::Album => data
            .o("album")
            .arr("itemlist")
            .iter()
            .filter(|x| !x.s("mid").is_empty())
            .map(|x| SearchItem::Album {
                display_id: x.s("mid"),
                name: clean(&x.s("name")),
                artists: split(x.s("singer")),
                song_count: 0,
                publish_date: String::new(),
            })
            .collect(),
        SearchKind::Playlist => Vec::new(),
    }
}

/// Converts `req_1.data.body` of a `DoSearchForQQMusicMobile` response.
pub fn parse_search(body: &Value, kind: SearchKind) -> Vec<SearchItem> {
    match kind {
        SearchKind::Song => body
            .arr("item_song")
            .iter()
            .filter(|s| !s.s("mid").is_empty())
            .map(|s| SearchItem::Song {
                display_id: s.s("mid"),
                title: {
                    let t = clean(&s.s("title"));
                    if t.is_empty() { clean(&s.s("name")) } else { t }
                },
                artists: clean_names(s.arr("singer")),
                album: clean(&s.o("album").s("name")),
                duration_ms: s.i("interval") * 1000,
            })
            .collect(),
        SearchKind::Album => body
            .arr("item_album")
            .iter()
            .filter(|a| !a.s("albummid").is_empty())
            .map(|a| SearchItem::Album {
                display_id: a.s("albummid"),
                name: clean(&a.s("name")),
                artists: {
                    let list = clean_names(a.arr("singer_list"));
                    if list.is_empty() {
                        vec![clean(&a.s("singer"))]
                    } else {
                        list
                    }
                },
                song_count: a.i("song_num"),
                publish_date: a.s("publish_date"),
            })
            .collect(),
        SearchKind::Playlist => body
            .arr("item_songlist")
            .iter()
            .filter(|p| !p.s("dissid").is_empty())
            .map(|p| {
                let description = clean(&p.s("description"));
                SearchItem::Playlist {
                    display_id: p.s("dissid"),
                    name: clean(&p.s("dissname")),
                    author: clean(&p.s("nickname")),
                    song_count: leading_number(&description),
                    description,
                    play_count: p.i("listennum"),
                }
            })
            .collect(),
    }
}

static CONTENT_RES: LazyLock<[(Regex, &'static str); 3]> = LazyLock::new(|| {
    [
        (
            Regex::new(r"(?s)<content\b[^>]*>(.*?)</content>").unwrap(),
            "orig",
        ),
        (
            Regex::new(r"(?s)<contentts\b[^>]*>(.*?)</contentts>").unwrap(),
            "ts",
        ),
        (
            Regex::new(r"(?s)<contentroma\b[^>]*>(.*?)</contentroma>").unwrap(),
            "roma",
        ),
    ]
});

fn strip_cdata(s: &str) -> &str {
    let t = s.trim();
    t.strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
        .unwrap_or(t)
        .trim()
}

/// Extracts `LyricContent` of the `Lyric_1` element from a decrypted QRC XML document. The attribute value may
/// contain unescaped quotes, so it ends at the last `"` that closes the element.
pub fn extract_lyric_content(xml: &str) -> Option<String> {
    let start_tag = xml.find("<Lyric_1")?;
    let attr = xml[start_tag..].find("LyricContent=\"")? + start_tag + "LyricContent=\"".len();
    let rest = &xml[attr..];
    let end = ["\"/>", "\" />", "\"\n/>", "\">"]
        .iter()
        .filter_map(|m| rest.rfind(m))
        .max()?;
    Some(html_escape::decode_html_entities(&rest[..end]).into_owned())
}

/// Parses the `lyric_download.fcg` response into (original, translation, transliteration) QRC / LRC texts.
pub fn parse_lyric_response(body: &str) -> (String, String, String) {
    let body = body.replace("<!--", "").replace("-->", "");
    let mut out = [String::new(), String::new(), String::new()];
    for (i, (re, _name)) in CONTENT_RES.iter().enumerate() {
        let Some(c) = re.captures(&body) else {
            continue;
        };
        let inner = strip_cdata(&c[1]);
        if inner.is_empty() {
            continue;
        }
        let text = if qrc::is_hex(inner) {
            match qrc::decrypt(inner) {
                Some(t) => t,
                None => {
                    tracing::warn!("QQ lyric decryption failed");
                    continue;
                }
            }
        } else {
            inner.to_owned()
        };
        out[i] = if text.contains("<?xml") {
            extract_lyric_content(&text).unwrap_or(text)
        } else {
            text
        };
    }
    let [a, b, c] = out;
    (a, b, c)
}

/// QQ share links of other pages, rewritten to the canonical form.
static SHARE_SONG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"playsong\.html\?songid=([^&]*)(&.*)?$").unwrap());
static SHARE_ALBUM_MID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"album\.html\?albummid=([^&]*)(&.*)?$").unwrap());
static SHARE_ALBUM_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"album\.html\?(.*&)?albumId=([^&]*)(&.*)?$").unwrap());
static SHARE_PLAYLIST_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"taoge\.html\?id=([^&]*)(&.*)?$").unwrap());

#[async_trait]
impl MusicProvider for QqMusic {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn rewrite_share_link(&self, input: &str) -> String {
        if let Some(c) = SHARE_SONG_RE.captures(input) {
            return SHARE_SONG_RE
                .replace(input, format!("songDetail/{}", &c[1]))
                .into_owned();
        }
        if let Some(c) = SHARE_ALBUM_MID_RE.captures(input) {
            return SHARE_ALBUM_MID_RE
                .replace(input, format!("albumDetail/{}", &c[1]))
                .into_owned();
        }
        if let Some(c) = SHARE_ALBUM_ID_RE.captures(input) {
            let tail = c.get(3).map_or("", |m| m.as_str());
            return SHARE_ALBUM_ID_RE
                .replace(input, format!("albumDetail/{}{}", &c[2], tail))
                .into_owned();
        }
        if let Some(c) = SHARE_PLAYLIST_RE.captures(input) {
            return SHARE_PLAYLIST_RE
                .replace(input, format!("playlist/{}", &c[1]))
                .into_owned();
        }
        input.to_owned()
    }

    fn short_link(&self, input: &str) -> Option<String> {
        input.contains("fcgi-bin/u").then(|| {
            input
                .split_whitespace()
                .find(|w| w.contains("fcgi-bin/u"))
                .unwrap_or(input)
                .to_owned()
        })
    }

    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        let ty = match kind {
            SearchKind::Song => 0,
            SearchKind::Album => 2,
            SearchKind::Playlist => 3,
        };
        // The mobile search answers without a signed-in cookie (the desktop one returns 2001 since 2026).
        let body = json!({
            "comm": { "ct": 11, "cv": "1003006", "uin": "0" },
            "req_1": {
                "method": "DoSearchForQQMusicMobile",
                "module": "music.search.SearchCgiService",
                "param": { "num_per_page": 20, "page_num": 1, "query": keyword, "search_type": ty }
            }
        });
        // Anonymous requests are often answered with 2001 ("sign in") and succeed a moment later.
        let mut last_code = (0, 0);
        for (attempt, delay_ms) in [0u64, 800, 1600, 3000].into_iter().enumerate() {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
            let resp = self.post_json(cx, MUSICU, &body).await?;
            let req = resp.o("req_1");
            if resp.i("code") == 0
                && req.i("code") == 0
                && req.o("data").i("code") == 0
                && !req.o("data").o("body").is_null()
            {
                return Ok(SearchResults {
                    provider: ProviderId::QQ,
                    kind,
                    items: parse_search(req.o("data").o("body"), kind),
                });
            }
            last_code = (resp.i("code"), req.i("code"));
            if req.i("code") != NEED_LOGIN_CODE {
                break;
            }
            tracing::debug!("QQ search answered {NEED_LOGIN_CODE}, retrying");
        }
        if last_code.1 == NEED_LOGIN_CODE {
            // The suggestion endpoint always answers, with a few songs or albums: better than nothing.
            if kind != SearchKind::Playlist
                && let Ok(items) = self.smartbox(cx, keyword, kind).await
                && !items.is_empty()
            {
                return Ok(SearchResults {
                    provider: ProviderId::QQ,
                    kind,
                    items,
                });
            }
            return Err(Error::NeedLogin);
        }
        Err(Error::Network(format!(
            "QQ search code {}/{}",
            last_code.0, last_code.1
        )))
    }

    async fn songs(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<(String, Result<Song>)>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let r = self.song_info(cx, id).await.map(|v| to_song(&v));
            out.push((id.clone(), r));
        }
        Ok(out)
    }

    async fn album(&self, cx: &RequestCx, id: &str) -> Result<Album> {
        let key = if id.chars().all(|c| c.is_ascii_digit()) {
            "albumid"
        } else {
            "albummid"
        };
        let v = parse_json(
            &self
                .post_form(
                    cx,
                    "https://c.y.qq.com/v8/fcg-bin/fcg_v8_album_info_cp.fcg",
                    &[(key, id)],
                )
                .await?,
        )?;
        let data = v.o("data");
        if v.i("code") != 0 || data.is_null() {
            return Err(Error::AlbumNotExist);
        }
        Ok(Album {
            id: id.to_owned(),
            name: data.s("name"),
            company: data.s("company"),
            description: data.s("desc"),
            publish_date: data.s("aDate"),
            songs: data
                .arr("list")
                .iter()
                .map(|s| SongSummary {
                    id: s.s("songid"),
                    display_id: s.s("songmid"),
                    name: s.s("songname"),
                    artists: names(s.arr("singer")),
                })
                .collect(),
        })
    }

    async fn playlist(&self, cx: &RequestCx, id: &str) -> Result<Playlist> {
        let v = parse_json(
            &self
                .post_form(
                    cx,
                    "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg",
                    &[
                        ("disstid", id),
                        ("format", "json"),
                        ("outCharset", "utf8"),
                        ("type", "1"),
                        ("json", "1"),
                        ("utf8", "1"),
                        ("onlysong", "0"),
                        ("new_format", "1"),
                    ],
                )
                .await?,
        )?;
        let Some(pl) = v.arr("cdlist").iter().find(|p| !p.is_null()) else {
            return Err(Error::PlaylistNotExist);
        };
        if v.i("code") != 0 {
            return Err(Error::PlaylistNotExist);
        }
        Ok(Playlist {
            id: id.to_owned(),
            name: pl.s("dissname"),
            author: pl.s("nickname"),
            description: pl.s("desc"),
            songs: pl
                .arr("songlist")
                .iter()
                .filter(|s| !s.s("id").is_empty() && !s.s("mid").is_empty())
                .map(|s| SongSummary {
                    id: s.s("id"),
                    display_id: s.s("mid"),
                    name: {
                        let t = s.s("title");
                        if t.is_empty() { s.s("name") } else { t }
                    },
                    artists: names(s.arr("singer")),
                })
                .collect(),
        })
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, verbatim: bool) -> Result<RawLyrics> {
        let body = self
            .post_form(
                cx,
                "https://c.y.qq.com/qqmusic/fcgi-bin/lyric_download.fcg",
                &[
                    ("version", "15"),
                    ("miniversion", "82"),
                    ("lrctype", "4"),
                    ("musicid", &song.id),
                ],
            )
            .await?;
        let (orig, trans, roma) = parse_lyric_response(&body);
        let wrap = |t: String| (!t.trim().is_empty()).then(|| LyricText::new(LyricFormat::Qrc, t));
        let _ = verbatim; // QRC carries word timing; normalization decides how to render it.
        Ok(RawLyrics {
            original: wrap(orig),
            translation: wrap(trans),
            transliteration: wrap(roma),
        })
    }

    async fn song_link(&self, cx: &RequestCx, song: &SongRef) -> Result<String> {
        let body = json!({
            "req": {
                "method": "GetCdnDispatch",
                "module": "CDN.SrfCdnDispatchServer",
                "param": { "guid": random_digits(10), "calltype": "0", "userip": "" }
            },
            "req_0": {
                "method": "CgiGetVkey",
                "module": "vkey.GetVkeyServer",
                "param": {
                    "guid": "8348972662", "songmid": [song.display_id], "songtype": [1],
                    "uin": "0", "loginflag": 1, "platform": "20"
                }
            },
            "comm": { "uin": 0, "format": "json", "ct": 24, "cv": 0 }
        });
        let v = self.post_json(cx, MUSICU, &body).await?;
        let host = v
            .o("req")
            .o("data")
            .arr("sip")
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let purl = v
            .o("req_0")
            .o("data")
            .arr("midurlinfo")
            .first()
            .map(|m| m.s("purl"))
            .unwrap_or_default();
        if v.i("code") == 0 && !host.is_empty() && !purl.is_empty() {
            Ok(host + &purl)
        } else {
            Err(Error::Unsupported("song link"))
        }
    }

    async fn check_login(&self, cx: &RequestCx) -> Result<LoginStatus> {
        let uin = cx.cookie().and_then(qq_uin).unwrap_or_default();
        let v = parse_json(
            &self
                .post_form(
                    cx,
                    "https://c.y.qq.com/rsc/fcgi-bin/fcg_get_profile_homepage.fcg",
                    &[
                        ("format", "json"),
                        ("cid", "205360838"),
                        ("userid", &uin),
                        ("reqfrom", "1"),
                    ],
                )
                .await?,
        )?;
        Ok(match v.i("code") {
            0 => {
                let nick = v.o("data").o("creator").s("nick");
                LoginStatus::Valid {
                    nickname: (!nick.is_empty()).then_some(nick),
                }
            }
            1000 => LoginStatus::Invalid,
            other => LoginStatus::Unknown {
                reason: format!("code {other}"),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smartbox_fallback() {
        let data: Value = serde_json::from_str(
            r#"{"song":{"itemlist":[{"id":"97773","mid":"0039MnYb0qxYhV","name":"晴天","singer":"周杰伦"}]},
                "album":{"itemlist":[{"id":"8220","mid":"000MkMni19ClKG","name":"叶惠美","singer":"周杰伦"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_smartbox(&data, SearchKind::Song)[0].display_id(),
            "0039MnYb0qxYhV"
        );
        assert_eq!(
            parse_smartbox(&data, SearchKind::Album)[0].title(),
            "叶惠美"
        );
        assert!(parse_smartbox(&data, SearchKind::Playlist).is_empty());
    }

    #[test]
    fn mobile_search_results_are_cleaned() {
        let body: Value = serde_json::from_str(r#"{
            "item_song":[{"id":97773,"mid":"0039MnYb0qxYhV","name":"晴天","title":"<em>晴天</em>","interval":269,
                "singer":[{"name":"周杰伦","title":"<em>周杰伦</em>"}],"album":{"name":"叶惠美"}}],
            "item_album":[{"albummid":"000MkMni19ClKG","name":"<em>叶惠美</em>","singer":"<em>周杰伦</em>",
                "singer_list":[{"name":"周杰伦"}],"publish_date":"2003-07-31","song_num":11}],
            "item_songlist":[{"dissid":"3805603854","dissname":"周杰伦 &amp; <em>晴天</em>","nickname":"歌单狂魔",
                "listennum":910675634,"description":"223首  包含「<em>晴天</em>」 歌单狂魔"}]}"#).unwrap();
        assert_eq!(
            parse_search(&body, SearchKind::Song),
            vec![SearchItem::Song {
                display_id: "0039MnYb0qxYhV".into(),
                title: "晴天".into(),
                artists: vec!["周杰伦".into()],
                album: "叶惠美".into(),
                duration_ms: 269_000
            }]
        );
        assert_eq!(
            parse_search(&body, SearchKind::Album),
            vec![SearchItem::Album {
                display_id: "000MkMni19ClKG".into(),
                name: "叶惠美".into(),
                artists: vec!["周杰伦".into()],
                song_count: 11,
                publish_date: "2003-07-31".into()
            }]
        );
        assert_eq!(
            parse_search(&body, SearchKind::Playlist),
            vec![SearchItem::Playlist {
                display_id: "3805603854".into(),
                name: "周杰伦 & 晴天".into(),
                author: "歌单狂魔".into(),
                description: "223首  包含「晴天」 歌单狂魔".into(),
                play_count: 910_675_634,
                song_count: 223
            }]
        );
    }

    #[test]
    fn share_links() {
        let q = QqMusic::new();
        assert_eq!(
            q.rewrite_share_link("https://i.y.qq.com/v8/playsong.html?songid=12345&source=qq"),
            "https://i.y.qq.com/v8/songDetail/12345"
        );
        assert_eq!(
            q.rewrite_share_link("https://y.qq.com/m/album.html?albummid=003abc"),
            "https://y.qq.com/m/albumDetail/003abc"
        );
        assert_eq!(
            q.rewrite_share_link("https://y.qq.com/m/album.html?ADTAG=x&albumId=42&y=1"),
            "https://y.qq.com/m/albumDetail/42&y=1"
        );
        assert_eq!(
            q.rewrite_share_link("https://y.qq.com/m/taoge.html?id=777"),
            "https://y.qq.com/m/playlist/777"
        );
    }

    #[test]
    fn links_resolve() {
        let mut r = ProviderRegistry::new();
        r.register(QqMusic::new());
        let t = |s: &str| match resolve_input_offline(r.all(), s, &ProviderId::QQ, SearchKind::Song)
            .unwrap()
        {
            lyricbridge_core::provider::Resolution::Target(t) => (t.kind, t.id),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            t("0039MnYb0qxYhV"),
            (SearchKind::Song, "0039MnYb0qxYhV".into())
        );
        assert_eq!(
            t("https://y.qq.com/n/ryqq/songDetail/0039MnYb0qxYhV?x=1"),
            (SearchKind::Song, "0039MnYb0qxYhV".into())
        );
        assert_eq!(
            t("https://y.qq.com/n/ryqq/playlist/7256912512"),
            (SearchKind::Playlist, "7256912512".into())
        );
        assert!(matches!(
            resolve_input_offline(
                r.all(),
                "https://c6.y.qq.com/base/fcgi-bin/u?__=abc",
                &ProviderId::QQ,
                SearchKind::Song
            )
            .unwrap(),
            lyricbridge_core::provider::Resolution::ShortLink { .. }
        ));
    }

    #[test]
    fn lyric_xml() {
        let inner = r#"<?xml version="1.0" encoding="utf-8"?><QrcInfos><LyricInfo LyricCount="1"><Lyric_1 LyricType="1" LyricContent="[ti:x]
[1000,1000]"Hi"(1000,500) &amp; you(1500,500)"/></LyricInfo></QrcInfos>"#;
        let hex = qrc::encrypt(inner);
        let body = format!(
            "<?xml version=\"1.0\"?>\n<!--\n<QrcInfos><lyric><content><![CDATA[{hex}]]></content><contentts>[00:01.00]嗨</contentts></lyric></QrcInfos>\n-->"
        );
        let (orig, trans, roma) = parse_lyric_response(&body);
        assert_eq!(orig, "[ti:x]\n[1000,1000]\"Hi\"(1000,500) & you(1500,500)");
        assert_eq!(trans, "[00:01.00]嗨");
        assert_eq!(roma, "");
    }

    #[test]
    fn jsonp() {
        assert_eq!(
            strip_jsonp(
                "getOneSongInfoCallback({\"code\":0})",
                "getOneSongInfoCallback"
            ),
            Some("{\"code\":0}")
        );
    }
}
