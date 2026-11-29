//! Soda Music (汽水音乐). Port of `SodaMusicNativeApi` / `SodaMusicApi`.

use std::collections::HashSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use regex::Regex;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::util::{Json, names, parse_json, random_digits, text};

const APP_HOST: &str = "https://beta-luna.douyin.com";
const APP_UA: &str = "Luna/19.1.0 Android";
const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36";
const SEARCH_URL: &str = "https://open.douyin.com/api/luna/v1/platform/search/";
const TOKEN_URL: &str = "https://open.qishui.com/api/luna/v1/platform/client/token/get/";
const SDK_UA: &str = "LunaOpenSDK/1.0.10";
const MAX_PLAYLIST_PAGES: usize = 50;
const STATUS_NOT_FOUND: i64 = 1_000_005;
const ERR_TOKEN_EXPIRED: i64 = 28_001_008;

static SHORT_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://qishui\.douyin\.com/s/[A-Za-z0-9]+/?").unwrap());

/// Small cache of `seo_track` responses: song details and lyrics come from the same request.
struct Cache(std::sync::Mutex<std::collections::HashMap<String, Value>>);

impl Cache {
    fn new() -> Self {
        Self(std::sync::Mutex::new(std::collections::HashMap::new()))
    }
    fn get(&self, k: &str) -> Option<Value> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(k)
            .cloned()
    }
    fn put(&self, k: &str, v: Value) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 512 {
            m.clear();
        }
        m.insert(k.to_owned(), v);
    }
}

pub struct Soda {
    descriptor: ProviderDescriptor,
    token: Mutex<Option<String>>,
    tracks: Cache,
}

impl Default for Soda {
    fn default() -> Self {
        Self::new()
    }
}

/// A new anonymous device id: `7` followed by 18 digits.
pub fn new_device_id() -> String {
    format!("7{}", random_digits(18))
}

fn cover(v: &Value) -> String {
    let uri = v.s("uri");
    let host = v
        .arr("urls")
        .iter()
        .filter_map(Value::as_str)
        .find(|u| !u.trim().is_empty())
        .unwrap_or_default();
    if host.is_empty() || uri.is_empty() {
        String::new()
    } else {
        format!("{host}{uri}~c5_500x500.jpg")
    }
}

/// `yyyy-MM-dd` of a release date in Unix seconds (China time).
fn release_date(secs: i64) -> String {
    crate::util::date_from_ms(secs * 1000)
}

fn to_song(display_id: &str, track: &Value) -> Song {
    let album = track.o("album");
    Song {
        provider: ProviderId::SODA,
        id: track.s("id"),
        display_id: display_id.to_owned(),
        name: track.s("name"),
        artists: names(track.arr("artists")),
        album: album.s("name"),
        cover_url: cover(album.o("url_cover")),
        duration_ms: track.i("duration"),
        publish_date: release_date(album.i("release_date")),
        isrc: None,
    }
}

fn to_summary(track: &Value) -> SongSummary {
    SongSummary {
        id: track.s("id"),
        display_id: track.s("id"),
        name: track.s("name"),
        artists: names(track.arr("artists")),
    }
}

/// Song rows of a platform search response.
pub fn parse_search(v: &Value) -> Vec<SearchItem> {
    let groups = v.o("data").arr("result_groups");
    let group = groups
        .iter()
        .find(|g| g.s("id") == "tracks")
        .or_else(|| groups.iter().find(|g| !g.is_null()));
    let Some(group) = group else { return vec![] };
    group
        .arr("data")
        .iter()
        .filter_map(|item| {
            let track = item.o("entity").o("track");
            let info = track.o("base_info");
            let id = info.s("id");
            (!id.trim().is_empty()).then(|| SearchItem::Song {
                display_id: id,
                title: info.s("name"),
                artists: names(track.o("related_info").arr("artist_links")),
                album: track.o("related_info").o("album_link").s("name"),
                duration_ms: info.i("duration_ms"),
            })
        })
        .collect()
}

/// Translation of a lyric: `cn`, else the first non-empty one.
fn translation_of(lyric: &Value) -> String {
    let t = lyric.o("translations");
    let cn = t.s("cn");
    if !cn.trim().is_empty() {
        return cn;
    }
    t.as_object()
        .and_then(|o| {
            o.values()
                .filter_map(Value::as_str)
                .find(|s| !s.trim().is_empty())
        })
        .unwrap_or_default()
        .to_owned()
}

impl Soda {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::SODA,
                name_key: "Enum.SearchSourceEnum.SODA_MUSIC",
                name: "Soda Music",
                website: None,
                song_page_template: "https://music.douyin.com/qishui/share/track?track_id={id}",
                link: LinkSpec {
                    host: "qishui",
                    keywords: &[
                        (SearchKind::Song, "track_id="),
                        (SearchKind::Album, "album_id="),
                        (SearchKind::Playlist, "playlist_id="),
                    ],
                    id_rule: IdRule::Numeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: true,
                    translation: true,
                    transliteration: false,
                    isrc: false,
                },
                auth: AuthKind::DeviceId,
            },
            token: Mutex::new(None),
            tracks: Cache::new(),
        }
    }

    async fn send(&self, req: reqwest::RequestBuilder, ua: &str) -> Result<Value> {
        let body = text(req.header("User-Agent", ua).send().await?).await?;
        if body.trim().is_empty() {
            // Risk control answers 200 with an empty body.
            return Err(Error::Network(
                "Soda Music returned an empty response".into(),
            ));
        }
        parse_json(&body)
    }

    fn device_id(cx: &RequestCx) -> String {
        cx.credential(CRED_DEVICE_ID)
            .map(str::to_owned)
            .unwrap_or_else(new_device_id)
    }

    fn platform_params(cx: &RequestCx) -> Vec<(String, String)> {
        let d = Self::device_id(cx);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let fixed: [(&str, &str); 19] = [
            ("aid", "765213"),
            ("app_id", "765213"),
            ("app_name", "byte_autoservice_lite"),
            ("version_code", "100010"),
            ("version_name", "1.0.10"),
            ("channel", "bydSong"),
            ("sdk_aid", "753999"),
            ("caller_name", "luna_open_sdk"),
            ("sdk_version_code", "100000100"),
            ("sdk_version_name", "0.0.1"),
            ("sdk_channel", "Test"),
            ("vehicle_type", "BYD"),
            ("device_brand", "BYD"),
            ("device_type", "BYD"),
            ("device_platform", "android"),
            ("resolution", "1920x1080"),
            ("os_version", "13"),
            ("ac", "wifi"),
            ("device_id", ""),
        ];
        let mut v: Vec<(String, String)> = fixed
            .iter()
            .map(|(k, val)| {
                (
                    k.to_string(),
                    if *k == "device_id" {
                        d.clone()
                    } else {
                        val.to_string()
                    },
                )
            })
            .collect();
        v.push(("did".into(), d.clone()));
        v.push(("iid".into(), d.clone()));
        v.push(("vehicle_id".into(), format!("qishui-{d}")));
        v.push(("_timestamp".into(), now.to_string()));
        v.push((
            "_nonce".into(),
            (rand::random::<u32>() % 1_000_000_000).to_string(),
        ));
        v
    }

    async fn client_token(&self, cx: &RequestCx) -> Option<String> {
        let mut guard = self.token.lock().await;
        if let Some(t) = guard.as_ref() {
            return Some(t.clone());
        }
        let mut params = Self::platform_params(cx);
        params.push(("trigger_type".into(), "cold_start".into()));
        match self
            .send(cx.http.get(TOKEN_URL).query(&params), SDK_UA)
            .await
        {
            Ok(v) if v.i("err_no") == 0 && !v.s("client_token").is_empty() => {
                let t = v.s("client_token");
                *guard = Some(t.clone());
                Some(t)
            }
            Ok(v) => {
                tracing::warn!(
                    "Soda client token failed: {} {}",
                    v.i("err_no"),
                    v.s("err_msg")
                );
                None
            }
            Err(e) => {
                tracing::warn!("Soda client token failed: {e}");
                None
            }
        }
    }

    async fn track(&self, cx: &RequestCx, id: &str) -> Result<Value> {
        if let Some(v) = self.tracks.get(id) {
            return Ok(v);
        }
        let url = format!("{APP_HOST}/luna/h5/seo_track");
        let v = self
            .send(
                cx.http
                    .get(url)
                    .query(&[("device_platform", "web"), ("track_id", id)]),
                WEB_UA,
            )
            .await?;
        let track = v.o("seo_track").o("track");
        if v.i("status_code") != 0 || track.s("id").trim().is_empty() {
            if v.i("status_code") != STATUS_NOT_FOUND {
                tracing::warn!(
                    "Soda track {id} failed: {}",
                    v.o("status_info").s("status_msg")
                );
            }
            return Err(Error::SongNotExist);
        }
        self.tracks.put(id, v.clone());
        Ok(v)
    }

    async fn playlist_page(&self, cx: &RequestCx, id: &str, cursor: Option<&str>) -> Result<Value> {
        let mut body = json!({ "playlist_id": id });
        if let Some(c) = cursor.filter(|c| !c.is_empty()) {
            body["cursor"] = json!(c);
        }
        self.send(
            cx.http
                .post(format!("{APP_HOST}/luna/playlist/detail"))
                .json(&body),
            APP_UA,
        )
        .await
    }
}

#[async_trait]
impl MusicProvider for Soda {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn short_link(&self, input: &str) -> Option<String> {
        SHORT_LINK_RE.find(input).map(|m| m.as_str().to_owned())
    }

    fn init_credentials(&self, creds: &mut Credentials) -> bool {
        let ok = creds
            .get(CRED_DEVICE_ID)
            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
        if ok {
            return false;
        }
        creds.insert(CRED_DEVICE_ID.into(), new_device_id());
        true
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
        let search_id = uuid::Uuid::new_v4().to_string();
        let body = json!({
            "q": keyword, "cursor": "0", "search_id": search_id, "from_search_id": search_id,
            "search_method": "input", "search_type": "track", "search_scene": "normal", "scene_name": "search",
            "ab_param": "", "last_viewed_media": {}, "common_params": {}
        });
        for attempt in 0..2 {
            let token = self.client_token(cx).await;
            let mut req = cx
                .http
                .post(SEARCH_URL)
                .query(&Self::platform_params(cx))
                .json(&body);
            if let Some(t) = &token {
                req = req.header("access-token", t);
            }
            let v = self.send(req, SDK_UA).await?;
            let err = v.i("err_no");
            if err == ERR_TOKEN_EXPIRED && attempt == 0 {
                *self.token.lock().await = None;
                continue;
            }
            if err != 0 {
                return Err(Error::Network(format!(
                    "Soda search error {err}: {}",
                    v.s("err_msg")
                )));
            }
            return Ok(SearchResults {
                provider: ProviderId::SODA,
                kind,
                items: parse_search(&v),
            });
        }
        Err(Error::Network("Soda search token expired".into()))
    }

    async fn songs(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<(String, Result<Song>)>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let r = self
                .track(cx, id)
                .await
                .map(|v| to_song(id, v.o("seo_track").o("track")));
            out.push((id.clone(), r));
        }
        Ok(out)
    }

    async fn album(&self, cx: &RequestCx, id: &str) -> Result<Album> {
        let v = self
            .send(cx.http.get(format!("{APP_HOST}/luna/albums/{id}")), WEB_UA)
            .await?;
        let info = v.o("album_info");
        if v.i("status_code") != 0 || info.is_null() {
            return Err(Error::AlbumNotExist);
        }
        Ok(Album {
            id: id.to_owned(),
            name: info.s("name"),
            company: info.s("company"),
            description: String::new(),
            publish_date: release_date(info.i("release_date")),
            songs: v
                .arr("tracks")
                .iter()
                .filter(|t| !t.s("id").trim().is_empty())
                .map(to_summary)
                .collect(),
        })
    }

    async fn playlist(&self, cx: &RequestCx, id: &str) -> Result<Playlist> {
        let first = self.playlist_page(cx, id, None).await?;
        let pl = first.o("playlist");
        if first.i("status_code") != 0 || pl.is_null() {
            return Err(Error::PlaylistNotExist);
        }
        let mut resources: Vec<Value> = first.arr("media_resources").to_vec();
        let mut cursor = first.s("next_cursor");
        let mut seen = HashSet::new();
        let mut last_count = resources.len();
        let mut page = 1;
        while page < MAX_PLAYLIST_PAGES
            && last_count > 0
            && !cursor.is_empty()
            && seen.insert(cursor.clone())
        {
            match self.playlist_page(cx, id, Some(&cursor)).await {
                Ok(next) if next.i("status_code") == 0 => {
                    let items = next.arr("media_resources");
                    last_count = items.len();
                    resources.extend_from_slice(items);
                    cursor = next.s("next_cursor");
                }
                _ => break,
            }
            page += 1;
        }
        let mut ids = HashSet::new();
        let songs = resources
            .iter()
            .map(|m| m.o("entity").o("track_wrapper").o("track"))
            .filter(|t| !t.s("id").trim().is_empty())
            .filter(|t| ids.insert(t.s("id")))
            .map(to_summary)
            .collect();
        Ok(Playlist {
            id: id.to_owned(),
            name: pl.s("title"),
            author: pl.o("owner").s("nickname"),
            description: pl.s("desc"),
            songs,
        })
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, verbatim: bool) -> Result<RawLyrics> {
        let v = self.track(cx, &song.display_id).await?;
        let lyric = v.o("lyric");
        let content = lyric.s("content");
        if content.trim().is_empty() {
            return Ok(RawLyrics::default());
        }
        let original = Some(LyricText::new(LyricFormat::Krc, content));
        if verbatim {
            // Like NetEase: only the original has word timing.
            return Ok(RawLyrics {
                original,
                ..Default::default()
            });
        }
        let trans = translation_of(lyric);
        Ok(RawLyrics {
            original,
            translation: (!trans.trim().is_empty()).then(|| LyricText::lrc(trans)),
            transliteration: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!(
            "{}/../../tests/fixtures/soda/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        parse_json(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn parses_search_fixture() {
        let items = parse_search(&fixture("search.json"));
        assert!(!items.is_empty());
        assert!(items.iter().all(|i| !i.display_id().is_empty()));
    }

    #[test]
    fn parses_seo_fixture() {
        let v = fixture("seo_zh.json");
        let track = v.o("seo_track").o("track");
        let song = to_song("x", track);
        assert!(!song.name.is_empty());
        assert!(
            song.cover_url.ends_with("~c5_500x500.jpg"),
            "{}",
            song.cover_url
        );
        assert!(!v.o("lyric").s("content").is_empty());
    }

    #[test]
    fn device_ids() {
        let id = new_device_id();
        assert_eq!(id.len(), 19);
        assert!(id.starts_with('7'));
        let s = Soda::new();
        let mut c = Credentials::new();
        assert!(s.init_credentials(&mut c));
        assert!(!s.init_credentials(&mut c));
    }
}
