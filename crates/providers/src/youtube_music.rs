//! YouTube Music, through the InnerTube API that music.youtube.com uses.
//!
//! * Search: `youtubei/v1/search` with the "songs" filter.
//! * Song details: `youtubei/v1/player` (`videoDetails`).
//! * Lyrics: `youtubei/v1/next` gives the lyrics browse id (`MPLYt…`), then `youtubei/v1/browse` returns the
//!   lyrics. Anonymous requests get plain text; when a response carries timed lines (`timedLyricsData` with
//!   `cueRange`) they are turned into LRC.
//!
//! Songs are identified by their video id. No account is needed.

use async_trait::async_trait;
use lyricbridge_core::lyric::Timestamp;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::{Value, json};

use crate::memo::Memo;
use crate::util::{Json, parse_json, text};

const API: &str = "https://music.youtube.com/youtubei/v1";
const WEB_CLIENT: (&str, &str) = ("WEB_REMIX", "1.20241127.01.00");
const ANDROID_CLIENT: (&str, &str) = ("ANDROID_MUSIC", "7.21.50");
/// "Songs" filter of the search endpoint.
const SONGS_FILTER: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";

pub struct YouTubeMusic {
    descriptor: ProviderDescriptor,
    songs: Memo,
}

impl Default for YouTubeMusic {
    fn default() -> Self {
        Self::new()
    }
}

/// Every value stored under `key`, depth first.
fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key {
                    out.push(x);
                }
                find_all(x, key, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find_all(x, key, out)),
        _ => {}
    }
}

fn first<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    let mut out = Vec::new();
    find_all(v, key, &mut out);
    out.into_iter().next()
}

fn runs_text(v: &Value) -> String {
    v.arr("runs").iter().map(|r| r.s("text")).collect()
}

fn parse_duration(s: &str) -> i64 {
    s.split(':')
        .try_fold(0i64, |acc, p| {
            p.trim().parse::<i64>().ok().map(|n| acc * 60 + n)
        })
        .map_or(0, |s| s * 1000)
}

/// Song rows of a search response: (video id, title, artists, album, duration ms).
pub fn parse_search(v: &Value) -> Vec<(String, String, Vec<String>, String, i64)> {
    let mut rows = Vec::new();
    find_all(v, "musicResponsiveListItemRenderer", &mut rows);
    rows.into_iter()
        .filter_map(|r| {
            let video_id = r.o("playlistItemData").s("videoId");
            if video_id.is_empty() {
                return None;
            }
            let cols = r.arr("flexColumns");
            let col = |i: usize| {
                cols.get(i)
                    .map(|c| {
                        c.o("musicResponsiveListItemFlexColumnRenderer")
                            .o("text")
                            .clone()
                    })
                    .unwrap_or(Value::Null)
            };
            let title = runs_text(&col(0));
            let (mut artists, mut album, mut duration) = (Vec::new(), String::new(), 0);
            for run in col(1).arr("runs") {
                let t = run.s("text");
                let page = first(run, "pageType")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if page.ends_with("ARTIST") {
                    artists.push(t);
                } else if page.ends_with("ALBUM") {
                    album = t;
                } else if t.contains(':') && t.chars().all(|c| c.is_ascii_digit() || c == ':') {
                    duration = parse_duration(&t);
                }
            }
            Some((video_id, title, artists, album, duration))
        })
        .collect()
}

/// Lyrics of a browse response: LRC when timed lines are present, otherwise plain text.
pub fn parse_lyrics(v: &Value) -> Option<LyricText> {
    if let Some(lines) = first(v, "timedLyricsData").and_then(Value::as_array) {
        let timed: Vec<String> = lines
            .iter()
            .filter_map(|l| {
                let start = first(l, "startTimeMilliseconds")?;
                let ms = start
                    .as_i64()
                    .or_else(|| start.as_str().and_then(|s| s.parse().ok()))?;
                Some(format!(
                    "{}{}",
                    Timestamp(ms).format_default(),
                    l.s("lyricLine")
                ))
            })
            .collect();
        if !timed.is_empty() && timed.len() == lines.len() {
            return Some(LyricText::lrc(timed.join("\n")));
        }
        let plain: Vec<String> = lines.iter().map(|l| l.s("lyricLine")).collect();
        if !plain.is_empty() {
            return Some(LyricText::new(LyricFormat::Plain, plain.join("\n")));
        }
    }
    let shelf = first(v, "musicDescriptionShelfRenderer")?;
    let text = runs_text(shelf.o("description"));
    (!text.trim().is_empty()).then(|| LyricText::new(LyricFormat::Plain, text))
}

impl YouTubeMusic {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("youtube_music"),
                name_key: "Provider.YouTubeMusic",
                name: "YouTube Music",
                website: Some("https://music.youtube.com/"),
                song_page_template: "https://music.youtube.com/watch?v={id}",
                link: LinkSpec {
                    host: "youtube.com",
                    keywords: &[(SearchKind::Song, "watch?v=")],
                    id_rule: IdRule::Token,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song],
                    lookup_kinds: &[SearchKind::Song],
                    song_link: false,
                    verbatim: false,
                    translation: false,
                    transliteration: false,
                    isrc: false,
                },
                auth: AuthKind::None,
            },
            songs: Memo::default(),
        }
    }

    async fn call(
        &self,
        cx: &RequestCx,
        endpoint: &str,
        client: (&str, &str),
        mut body: Value,
    ) -> Result<Value> {
        let mut ctx = json!({ "clientName": client.0, "clientVersion": client.1, "hl": "en" });
        if client.0.starts_with("ANDROID") {
            ctx["androidSdkVersion"] = json!(34);
        }
        body["context"] = json!({ "client": ctx });
        let ua = if client.0.starts_with("ANDROID") {
            format!(
                "com.google.android.apps.youtube.music/{} (Linux; U; Android 14)",
                client.1
            )
        } else {
            lyricbridge_core::http::DEFAULT_USER_AGENT.to_owned()
        };
        let resp = cx
            .http
            .post(format!("{API}/{endpoint}?prettyPrint=false"))
            .header("User-Agent", ua)
            .header("Origin", "https://music.youtube.com")
            .json(&body)
            .send()
            .await?;
        parse_json(&text(resp).await?)
    }
}

#[async_trait]
impl MusicProvider for YouTubeMusic {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        if kind != SearchKind::Song {
            return Err(Error::SearchSongOnly);
        }
        let v = self
            .call(
                cx,
                "search",
                WEB_CLIENT,
                json!({ "query": keyword, "params": SONGS_FILTER }),
            )
            .await?;
        let items = parse_search(&v)
            .into_iter()
            .take(20)
            .map(|(id, title, artists, album, duration)| {
                self.songs.put(
                    id.clone(),
                    Song {
                        provider: self.descriptor.id.clone(),
                        id: id.clone(),
                        display_id: id.clone(),
                        name: title.clone(),
                        artists: artists.clone(),
                        album: album.clone(),
                        cover_url: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
                        duration_ms: duration,
                        publish_date: String::new(),
                        isrc: None,
                    },
                );
                SearchItem::Song {
                    display_id: id,
                    title,
                    artists,
                    album,
                    duration_ms: duration,
                }
            })
            .collect();
        Ok(SearchResults {
            provider: self.descriptor.id.clone(),
            kind,
            items,
        })
    }

    async fn songs(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<(String, Result<Song>)>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(s) = self.songs.get(id) {
                out.push((id.clone(), Ok(s)));
                continue;
            }
            let r = async {
                let v = self
                    .call(cx, "player", WEB_CLIENT, json!({ "videoId": id }))
                    .await?;
                let d = v.o("videoDetails");
                if d.s("title").is_empty() {
                    return Err(Error::SongNotExist);
                }
                let author = d.s("author").trim_end_matches(" - Topic").to_owned();
                let thumb = d
                    .o("thumbnail")
                    .arr("thumbnails")
                    .last()
                    .map(|t| t.s("url"))
                    .unwrap_or_default();
                Ok(Song {
                    provider: self.descriptor.id.clone(),
                    id: id.clone(),
                    display_id: id.clone(),
                    name: d.s("title"),
                    artists: if author.is_empty() {
                        vec![]
                    } else {
                        vec![author]
                    },
                    album: String::new(),
                    cover_url: thumb,
                    duration_ms: d.i("lengthSeconds") * 1000,
                    publish_date: String::new(),
                    isrc: None,
                })
            }
            .await;
            out.push((id.clone(), r));
        }
        Ok(out)
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, _verbatim: bool) -> Result<RawLyrics> {
        let next = self
            .call(
                cx,
                "next",
                WEB_CLIENT,
                json!({ "videoId": song.display_id }),
            )
            .await?;
        let browse_id = {
            let mut ids = Vec::new();
            find_all(&next, "browseId", &mut ids);
            ids.into_iter()
                .filter_map(Value::as_str)
                .find(|s| s.starts_with("MPLYt"))
                .map(str::to_owned)
        };
        let Some(browse_id) = browse_id else {
            return Ok(RawLyrics::default());
        };
        // The Android client returns timed lines when YouTube offers them; the web client plain text.
        for client in [ANDROID_CLIENT, WEB_CLIENT] {
            if let Ok(v) = self
                .call(cx, "browse", client, json!({ "browseId": browse_id }))
                .await
                && let Some(l) = parse_lyrics(&v)
            {
                return Ok(RawLyrics {
                    original: Some(l),
                    ..Default::default()
                });
            }
        }
        Ok(RawLyrics::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_shapes() {
        let timed = json!({"x":{"timedLyricsData":[
            {"lyricLine":"Look at the stars","cueRange":{"startTimeMilliseconds":"35660","endTimeMilliseconds":"38000"}},
            {"lyricLine":"Look how they shine","cueRange":{"startTimeMilliseconds":38460}}]}});
        assert_eq!(
            parse_lyrics(&timed).unwrap(),
            LyricText::lrc("[00:35.660]Look at the stars\n[00:38.460]Look how they shine")
        );
        let untimed = json!({"timedLyricsData":[{"lyricLine":"a"},{"lyricLine":"b"}]});
        assert_eq!(
            parse_lyrics(&untimed).unwrap(),
            LyricText::new(LyricFormat::Plain, "a\nb")
        );
        let shelf =
            json!({"musicDescriptionShelfRenderer":{"description":{"runs":[{"text":"a\nb"}]}}});
        assert_eq!(parse_lyrics(&shelf).unwrap().text, "a\nb");
    }

    #[test]
    fn links() {
        use lyricbridge_core::provider::{Resolution, resolve_input_offline};
        let mut r = ProviderRegistry::new();
        r.register(YouTubeMusic::new());
        let id = |s: &str| match resolve_input_offline(
            r.all(),
            s,
            &ProviderId::from("youtube_music"),
            SearchKind::Song,
        )
        .unwrap()
        {
            Resolution::Target(t) => t.id,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            id("https://music.youtube.com/watch?v=a-b_C1&list=RD"),
            "a-b_C1"
        );
        assert_eq!(id("yKNxeF4KMsY"), "yKNxeF4KMsY");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("4:29"), 269_000);
        assert_eq!(parse_duration("1:02:03"), 3_723_000);
    }
}
