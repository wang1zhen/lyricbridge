//! LRCLIB (<https://lrclib.net>): an open, crowd-sourced lyrics database with a free JSON API.
//!
//! No account or key is needed. Records carry `syncedLyrics` (LRC) and `plainLyrics`; there are no albums,
//! playlists or audio. LRCLIB asks clients to send a User-Agent naming the application.

use async_trait::async_trait;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::Value;

use crate::memo::Memo;
use crate::util::{Json, parse_json, text};

const API: &str = "https://lrclib.net/api";
const USER_AGENT: &str = concat!(
    "LyricBridge/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/wang1zhen/lyricbridge)"
);

pub struct Lrclib {
    descriptor: ProviderDescriptor,
    /// Whole records, so lyrics of a searched song need no second request.
    records: Memo<Value>,
}

impl Default for Lrclib {
    fn default() -> Self {
        Self::new()
    }
}

fn duration_ms(v: &Value) -> i64 {
    v.get_ci("duration")
        .and_then(Value::as_f64)
        .map(|d| (d * 1000.0).round() as i64)
        .unwrap_or_else(|| v.i("duration") * 1000)
}

fn artists(v: &Value) -> Vec<String> {
    v.s("artistName")
        .split([',', '&', '、'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Lrclib {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("lrclib"),
                name_key: "Provider.Lrclib",
                name: "LRCLIB",
                website: Some("https://lrclib.net/"),
                song_page_template: "https://lrclib.net/api/get/{id}",
                link: LinkSpec {
                    host: "lrclib.net",
                    keywords: &[(SearchKind::Song, "/get/")],
                    id_rule: IdRule::Numeric,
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
            records: Memo::default(),
        }
    }

    async fn get(&self, cx: &RequestCx, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        let resp = cx
            .http
            .get(url)
            .header("User-Agent", USER_AGENT)
            .query(query)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Err(Error::SongNotExist);
        }
        parse_json(&text(resp).await?)
    }

    fn to_song(&self, v: &Value) -> Song {
        let id = v.s("id");
        Song {
            provider: self.descriptor.id.clone(),
            id: id.clone(),
            display_id: id,
            name: v.s("trackName"),
            artists: artists(v),
            album: v.s("albumName"),
            cover_url: String::new(),
            duration_ms: duration_ms(v),
            publish_date: String::new(),
            isrc: None,
        }
    }

    async fn record(&self, cx: &RequestCx, id: &str) -> Result<Value> {
        if let Some(v) = self.records.get(id) {
            return Ok(v);
        }
        let v = self.get(cx, &format!("{API}/get/{id}"), &[]).await?;
        self.records.put(id, v.clone());
        Ok(v)
    }
}

#[async_trait]
impl MusicProvider for Lrclib {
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
            .get(cx, &format!("{API}/search"), &[("q", keyword)])
            .await?;
        let items = v
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|r| !r.s("syncedLyrics").is_empty() || !r.s("plainLyrics").is_empty())
            .take(20)
            .map(|r| {
                self.records.put(r.s("id"), r.clone());
                SearchItem::Song {
                    display_id: r.s("id"),
                    title: r.s("trackName"),
                    artists: artists(r),
                    album: r.s("albumName"),
                    duration_ms: duration_ms(r),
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
            out.push((
                id.clone(),
                self.record(cx, id).await.map(|v| self.to_song(&v)),
            ));
        }
        Ok(out)
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, _verbatim: bool) -> Result<RawLyrics> {
        let v = self.record(cx, &song.display_id).await?;
        let synced = v.s("syncedLyrics");
        let original = if !synced.trim().is_empty() {
            Some(LyricText::lrc(synced))
        } else {
            let plain = v.s("plainLyrics");
            (!plain.trim().is_empty()).then(|| LyricText::new(LyricFormat::Plain, plain))
        };
        Ok(RawLyrics {
            original,
            ..Default::default()
        })
    }
}
