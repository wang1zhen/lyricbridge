//! NetEase Cloud Music (网易云音乐). Port of `NetEaseMusicNativeApi` / `NetEaseMusicApi`.

mod crypto;

use std::time::Duration;

use async_trait::async_trait;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::{Value, json};

use crate::util::{Json, date_from_ms, names, parse_json, text};
use crypto::Weapi;
pub use crypto::decode_abroad;

const REFERER: &str = "https://music.163.com/";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/63.0.3239.132 Safari/537.36";
const DETAIL_BATCH: usize = 300;

pub struct NetEase {
    descriptor: ProviderDescriptor,
    weapi: Weapi,
    default_cookie: String,
}

impl Default for NetEase {
    fn default() -> Self {
        Self::new()
    }
}

impl NetEase {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::NETEASE,
                name_key: "Enum.SearchSourceEnum.NET_EASE_MUSIC",
                name: "NetEase Cloud Music",
                website: Some("https://music.163.com/"),
                song_page_template: "https://music.163.com/#/song?id={id}",
                link: LinkSpec {
                    host: "163.com",
                    keywords: &[
                        (SearchKind::Song, "song?id="),
                        (SearchKind::Album, "album?id="),
                        (SearchKind::Playlist, "playlist?id="),
                    ],
                    id_rule: IdRule::Numeric,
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
                    required_keys: &[&["MUSIC_U"]],
                },
            },
            weapi: Weapi::new(),
            default_cookie: format!("NMTID={}", uuid::Uuid::new_v4()),
        }
    }

    async fn post_form(&self, cx: &RequestCx, url: &str, form: &[(&str, String)]) -> Result<Value> {
        let cookie = cx
            .cookie()
            .map(str::to_owned)
            .unwrap_or_else(|| self.default_cookie.clone());
        let resp = cx
            .http
            .post(url)
            .header("Referer", REFERER)
            .header("User-Agent", USER_AGENT)
            .header("Cookie", cookie)
            .form(form)
            .send()
            .await?;
        parse_json(&text(resp).await?)
    }

    async fn weapi(&self, cx: &RequestCx, url: &str, payload: Value) -> Result<Value> {
        let form = self.weapi.prepare(&payload.to_string());
        self.post_form(cx, url, &form).await
    }

    async fn song_details(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        for (n, batch) in ids.chunks(DETAIL_BATCH).enumerate() {
            let c: Vec<Value> = batch.iter().map(|id| json!({ "id": id })).collect();
            let resp = self
                .weapi(
                    cx,
                    "https://music.163.com/weapi/v3/song/detail?csrf_token=",
                    json!({ "c": Value::Array(c).to_string(), "csrf_token": "" }),
                )
                .await?;
            if resp.i("code") == 200 {
                out.extend(resp.arr("songs").iter().cloned());
            }
            if (n + 1) % 2 == 0 {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        // Signed out, v3 answers 404 for some songs (often older Japanese releases) that the legacy
        // endpoint still describes.
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| !out.iter().any(|s| s.s("id") == **id))
            .collect();
        for batch in missing.chunks(100) {
            let list = batch
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let resp = cx
                .http
                .get("https://music.163.com/api/song/detail/")
                .header("Referer", REFERER)
                .header("User-Agent", USER_AGENT)
                .query(&[("ids", format!("[{list}]"))])
                .send()
                .await;
            let Ok(resp) = resp else { continue };
            if let Ok(v) = parse_json(&text(resp).await?) {
                out.extend(v.arr("songs").iter().map(from_legacy_detail));
            }
        }
        Ok(out)
    }
}

/// Renames the fields of a legacy `/api/song/detail` song to their v3 names (`ar`, `al`, `dt`).
fn from_legacy_detail(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        for (old, new) in [("artists", "ar"), ("album", "al"), ("duration", "dt")] {
            if let Some(x) = o.remove(old) {
                o.insert(new.to_owned(), x);
            }
        }
    }
    v
}

fn to_song(v: &Value, display_id: &str) -> Song {
    let publish = v.i("publishTime");
    Song {
        provider: ProviderId::NETEASE,
        id: v.s("id"),
        display_id: display_id.to_owned(),
        name: v.s("name"),
        artists: names(v.arr("ar")),
        album: v.o("al").s("name"),
        cover_url: v.o("al").s("picUrl"),
        duration_ms: v.i("dt"),
        publish_date: date_from_ms(publish),
        isrc: None,
    }
}

fn to_summary(v: &Value) -> SongSummary {
    SongSummary {
        id: v.s("id"),
        display_id: v.s("id"),
        name: v.s("name"),
        artists: names(v.arr("ar")),
    }
}

/// Converts a search `result` object.
pub fn parse_search(result: &Value, kind: SearchKind) -> Vec<SearchItem> {
    match kind {
        SearchKind::Song => result
            .arr("songs")
            .iter()
            .map(|s| SearchItem::Song {
                display_id: s.s("id"),
                title: s.s("name"),
                artists: names(s.arr("ar")),
                album: s.o("al").s("name"),
                duration_ms: s.i("dt"),
            })
            .collect(),
        SearchKind::Album => result
            .arr("albums")
            .iter()
            .map(|a| SearchItem::Album {
                display_id: a.s("id"),
                name: a.s("name"),
                artists: names(a.arr("artists")),
                song_count: a.i("size"),
                publish_date: date_from_ms(a.i("publishTime")),
            })
            .collect(),
        SearchKind::Playlist => result
            .arr("playlists")
            .iter()
            .map(|p| SearchItem::Playlist {
                display_id: p.s("id"),
                name: p.s("name"),
                author: p.o("creator").s("nickname"),
                description: p.s("description"),
                play_count: p.i("playCount"),
                song_count: p.i("trackCount"),
            })
            .collect(),
    }
}

/// The `result` of a cloud search response, decoded when the service encrypted it for overseas users.
fn search_result(resp: &Value) -> Result<Value> {
    let code = resp.s("code");
    if code == "50000005" {
        return Err(Error::NeedLogin);
    }
    let Some(result) = resp.get_ci("result").filter(|_| code == "200") else {
        return Err(Error::SongNotExist);
    };
    if resp.b("abroad") {
        let raw = result
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| result.to_string());
        let decoded = decode_abroad(&raw)
            .ok_or_else(|| Error::api("cannot decode the overseas search result"))?;
        parse_json(&decoded)
    } else {
        Ok(result.clone())
    }
}

fn decode_html(s: &str) -> String {
    html_escape::decode_html_entities(s).into_owned()
}

#[async_trait]
impl MusicProvider for NetEase {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        let ty = match kind {
            SearchKind::Song => "1",
            SearchKind::Album => "10",
            SearchKind::Playlist => "1000",
        };
        // The plain PC endpoint answers without signing in; the web (weapi) one now asks for a login.
        let form = [
            ("s", keyword.to_owned()),
            ("type", ty.to_owned()),
            ("limit", "20".to_owned()),
            ("offset", "0".to_owned()),
        ];
        let result = match self
            .post_form(cx, "https://music.163.com/api/cloudsearch/pc", &form)
            .await
            .and_then(|r| search_result(&r))
        {
            Ok(v) => v,
            Err(_) => {
                let resp = self
                    .weapi(
                        cx,
                        "https://music.163.com/weapi/cloudsearch/get/web",
                        json!({ "csrf_token": "", "s": keyword, "type": ty, "limit": "20", "offset": "0" }),
                    )
                    .await?;
                search_result(&resp)?
            }
        };
        Ok(SearchResults {
            provider: ProviderId::NETEASE,
            kind,
            items: parse_search(&result, kind),
        })
    }

    async fn songs(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<(String, Result<Song>)>> {
        let details = self.song_details(cx, ids).await?;
        Ok(ids
            .iter()
            .map(|id| {
                let r = details
                    .iter()
                    .find(|s| s.s("id") == *id)
                    .map(|s| to_song(s, id))
                    .ok_or(Error::SongNotExist);
                (id.clone(), r)
            })
            .collect())
    }

    async fn album(&self, cx: &RequestCx, id: &str) -> Result<Album> {
        let resp = self
            .weapi(
                cx,
                &format!("https://music.163.com/weapi/v1/album/{id}?csrf_token="),
                json!({ "csrf_token": "" }),
            )
            .await?;
        let album = resp.o("album");
        if resp.i("code") != 200 || album.is_null() {
            return Err(Error::AlbumNotExist);
        }
        Ok(Album {
            id: id.to_owned(),
            name: album.s("name"),
            company: album.s("company"),
            description: album.s("description"),
            publish_date: date_from_ms(album.i("publishTime")),
            songs: resp.arr("songs").iter().map(to_summary).collect(),
        })
    }

    async fn playlist(&self, cx: &RequestCx, id: &str) -> Result<Playlist> {
        let resp = self
            .weapi(
                cx,
                "https://music.163.com/weapi/v6/playlist/detail?csrf_token=",
                json!({ "csrf_token": "", "id": id, "offset": "0", "total": "true", "limit": "1000", "n": "1000" }),
            )
            .await?;
        match resp.i("code") {
            200 => {}
            20001 => return Err(Error::NeedLogin),
            _ => return Err(Error::PlaylistNotExist),
        }
        let pl = resp.o("playlist");
        if pl.is_null() {
            return Err(Error::PlaylistNotExist);
        }
        let ids: Vec<String> = pl
            .arr("trackIds")
            .iter()
            .map(|t| t.s("id"))
            .filter(|s| !s.is_empty())
            .collect();
        let details = self.song_details(cx, &ids).await?;
        let songs = ids
            .iter()
            .map(|id| match details.iter().find(|s| s.s("id") == *id) {
                Some(s) => to_summary(s),
                None => SongSummary {
                    id: id.clone(),
                    display_id: id.clone(),
                    name: String::new(),
                    artists: vec![],
                },
            })
            .collect();
        Ok(Playlist {
            id: id.to_owned(),
            name: pl.s("name"),
            author: pl.o("creator").s("nickname"),
            description: pl.s("description"),
            songs,
        })
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, verbatim: bool) -> Result<RawLyrics> {
        let resp = self
            .weapi(
                cx,
                "https://music.163.com/weapi/song/lyric?csrf_token=",
                json!({
                    "id": song.display_id, "os": "pc", "lv": "-1", "kv": "-1", "tv": "-1", "rv": "-1",
                    "yv": "-1", "ytv": "-1", "yrv": "-1", "csrf_token": ""
                }),
            )
            .await?;
        if resp.i("code") != 200 {
            return Err(Error::LyricNotExist);
        }
        let text_of = |key: &str| {
            let s = resp.o(key).s("lyric");
            (!s.is_empty()).then(|| decode_html(&s))
        };
        if verbatim && let Some(yrc) = text_of("yrc") {
            // Word timing only exists for the original; like the original app, translations are not used.
            return Ok(RawLyrics {
                original: Some(LyricText::new(LyricFormat::NeteaseYrc, yrc)),
                ..Default::default()
            });
        }
        // Without word timing (older songs have no YRC) fall back to the line-timed lyrics instead of nothing.
        Ok(RawLyrics {
            original: text_of("lrc").map(LyricText::lrc),
            translation: text_of("tlyric").map(LyricText::lrc),
            transliteration: text_of("romalrc").map(LyricText::lrc),
        })
    }

    async fn song_link(&self, cx: &RequestCx, song: &SongRef) -> Result<String> {
        let resp = self
            .weapi(
                cx,
                "https://music.163.com/weapi/song/enhance/player/url?csrf_token=",
                json!({ "ids": format!("[{}]", song.display_id), "br": "999000", "csrf_token": "" }),
            )
            .await?;
        if resp.i("code") != 200 {
            return Err(Error::Unsupported("song link"));
        }
        resp.arr("data")
            .iter()
            .find(|d| d.s("id") == song.display_id)
            .map(|d| d.s("url"))
            .filter(|u| !u.is_empty())
            .ok_or(Error::Unsupported("song link"))
    }

    async fn check_login(&self, cx: &RequestCx) -> Result<LoginStatus> {
        let resp = self
            .post_form(cx, "https://music.163.com/api/nuser/account/get", &[])
            .await?;
        let profile = resp.o("profile");
        if profile.is_null() {
            Ok(LoginStatus::Invalid)
        } else {
            let nick = profile.s("nickname");
            Ok(LoginStatus::Valid {
                nickname: (!nick.is_empty()).then_some(nick),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_results() {
        let v: Value = serde_json::from_str(
            r#"{"songs":[{"id":186016,"name":"晴天","ar":[{"name":"周杰伦"}],"al":{"name":"叶惠美"},"dt":269000}],"songCount":1}"#,
        )
        .unwrap();
        let items = parse_search(&v, SearchKind::Song);
        assert_eq!(
            items,
            vec![SearchItem::Song {
                display_id: "186016".into(),
                title: "晴天".into(),
                artists: vec!["周杰伦".into()],
                album: "叶惠美".into(),
                duration_ms: 269000
            }]
        );
    }

    #[test]
    fn links() {
        let reg = {
            let mut r = ProviderRegistry::new();
            r.register(NetEase::new());
            r
        };
        let t = |s: &str| match resolve_input_offline(
            reg.all(),
            s,
            &ProviderId::NETEASE,
            SearchKind::Song,
        )
        .unwrap()
        {
            lyricbridge_core::provider::Resolution::Target(t) => (t.kind, t.id),
            other => panic!("{other:?}"),
        };
        assert_eq!(t("186016"), (SearchKind::Song, "186016".into()));
        assert_eq!(
            t("https://music.163.com/#/song?id=186016&userid=1"),
            (SearchKind::Song, "186016".into())
        );
        assert_eq!(
            t("https://music.163.com/#/playlist?id=123"),
            (SearchKind::Playlist, "123".into())
        );
        assert_eq!(
            t("https://y.music.163.com/m/album?id=99&x=1"),
            (SearchKind::Album, "99".into())
        );
        assert!(
            resolve_input_offline(reg.all(), "abc", &ProviderId::NETEASE, SearchKind::Song)
                .is_err()
        );
    }
}
