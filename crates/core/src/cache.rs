//! Caches: an in-memory cache for the process lifetime and an on-disk cache with one JSON file per song.
//!
//! The disk cache also reads the original application's files (`NET_EASE_MUSIC_123.json`, PascalCase keys,
//! sources as integers), so the download manager can restore songs searched with the old app.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;
use crate::model::{Album, Lyrics, Playlist, SearchKind, SearchResults, Song};
use crate::provider::ProviderId;
use crate::storage::{safe_filename, write_atomic};

type Key = (ProviderId, String);

/// Process-lifetime cache of provider responses (port of `GlobalCache`).
#[derive(Default)]
pub struct MemoryCache {
    pub songs: DashMap<Key, Song>,
    pub lyrics: DashMap<(ProviderId, String, bool), Lyrics>,
    pub links: DashMap<Key, String>,
    pub albums: DashMap<Key, Album>,
    pub playlists: DashMap<Key, Playlist>,
    pub searches: DashMap<(ProviderId, SearchKind, String), SearchResults>,
}

impl MemoryCache {
    pub fn clear(&self) {
        self.songs.clear();
        self.lyrics.clear();
        self.links.clear();
        self.albums.clear();
        self.playlists.clear();
        self.searches.clear();
    }
}

/// One cached song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheEntry {
    pub provider: ProviderId,
    /// Display id the song was looked up by.
    pub song_id: String,
    /// 1-based position in the search that produced it.
    pub index: usize,
    pub song: Song,
    pub lyrics: Lyrics,
    /// Whether the lyrics are word-timed.
    pub verbatim: bool,
    #[serde(default)]
    pub song_link: Option<String>,
    /// Unix milliseconds.
    pub updated_at: i64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// On-disk song cache.
#[derive(Debug, Clone)]
pub struct DiskCache {
    dir: PathBuf,
    max_bytes: u64,
    /// Read-only folders with files of the original application.
    legacy_dirs: Vec<PathBuf>,
}

const LEGACY_PREFIXES: &[(&str, &str)] = &[
    ("NET_EASE_MUSIC", "netease"),
    ("QQ_MUSIC", "qq"),
    ("SODA_MUSIC", "soda"),
    ("网易云", "netease"),
    ("NetEase Music", "netease"),
    ("QQ音乐", "qq"),
    ("QQ Music", "qq"),
];

impl DiskCache {
    pub fn new(dir: impl Into<PathBuf>, max_size_mb: u32) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: u64::from(max_size_mb.max(1)) * 1024 * 1024,
            legacy_dirs: Vec::new(),
        }
    }

    pub fn with_legacy_dirs(mut self, dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        self.legacy_dirs = dirs.into_iter().filter(|d| *d != self.dir).collect();
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, provider: &ProviderId, song_id: &str) -> PathBuf {
        self.dir
            .join(format!("{}_{}.json", provider, safe_filename(song_id)))
    }

    fn legacy_paths(&self, provider: &ProviderId, song_id: &str) -> Vec<PathBuf> {
        let mut dirs = vec![self.dir.clone()];
        dirs.extend(self.legacy_dirs.iter().cloned());
        let mut out = Vec::new();
        for dir in dirs {
            for (prefix, id) in LEGACY_PREFIXES {
                if *id == provider.as_str() {
                    out.push(dir.join(format!("{prefix}_{song_id}.json")));
                }
            }
        }
        out
    }

    fn read_file(path: &Path) -> Option<CacheEntry> {
        let text = std::fs::read_to_string(path).ok()?;
        let text = text.trim_start_matches('\u{feff}');
        if let Ok(e) = serde_json::from_str::<CacheEntry>(text) {
            return Some(e);
        }
        parse_legacy_entry(text)
    }

    /// Loads a cached song whose lyrics match the requested word-timing mode.
    pub fn load(&self, provider: &ProviderId, song_id: &str, verbatim: bool) -> Option<CacheEntry> {
        self.find(provider, song_id)
            .filter(|e| e.verbatim == verbatim)
    }

    /// Loads a cached song regardless of its word-timing mode.
    pub fn find(&self, provider: &ProviderId, song_id: &str) -> Option<CacheEntry> {
        let primary = self.path_for(provider, song_id);
        std::iter::once(primary)
            .chain(self.legacy_paths(provider, song_id))
            .filter(|p| p.is_file())
            .find_map(|p| Self::read_file(&p))
    }

    /// Saves a song, keeping a previously stored audio link, and trims the folder to its size limit.
    pub fn save(&self, mut entry: CacheEntry) -> Result<()> {
        if entry.song_link.is_none()
            && let Some(old) = self.find(&entry.provider, &entry.song_id)
        {
            entry.song_link = old.song_link;
        }
        entry.updated_at = now_ms();
        std::fs::create_dir_all(&self.dir)?;
        let path = self.path_for(&entry.provider, &entry.song_id);
        write_atomic(&path, serde_json::to_string(&entry)?.as_bytes())?;
        for legacy in self.legacy_paths(&entry.provider, &entry.song_id) {
            if legacy.starts_with(&self.dir) && legacy != path {
                let _ = std::fs::remove_file(legacy);
            }
        }
        self.trim();
        Ok(())
    }

    pub fn update_song_link(&self, provider: &ProviderId, song_id: &str, link: &str) -> Result<()> {
        if link.trim().is_empty() {
            return Ok(());
        }
        if let Some(mut e) = self.find(provider, song_id) {
            e.song_link = Some(link.to_owned());
            e.provider = provider.clone();
            e.song_id = song_id.to_owned();
            self.save(e)?;
        }
        Ok(())
    }

    /// Deletes every file of a song (new and legacy names in the cache folder).
    pub fn delete(&self, provider: &ProviderId, song_id: &str) -> bool {
        let mut deleted = false;
        for p in std::iter::once(self.path_for(provider, song_id))
            .chain(self.legacy_paths(provider, song_id))
        {
            if p.starts_with(&self.dir) && std::fs::remove_file(&p).is_ok() {
                deleted = true;
            }
        }
        deleted
    }

    /// The most recently updated songs, newest first, one per (provider, id).
    pub fn load_recent(&self, verbatim: bool, limit: usize) -> Vec<CacheEntry> {
        let mut best: HashMap<(ProviderId, String), CacheEntry> = HashMap::new();
        let mut dirs = vec![self.dir.clone()];
        dirs.extend(self.legacy_dirs.iter().cloned());
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for f in rd.flatten() {
                let p = f.path();
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Some(e) = Self::read_file(&p) else {
                    continue;
                };
                if e.verbatim != verbatim || e.song_id.is_empty() {
                    continue;
                }
                let key = (e.provider.clone(), e.song_id.clone());
                if best.get(&key).is_none_or(|k| k.updated_at < e.updated_at) {
                    best.insert(key, e);
                }
            }
        }
        let mut v: Vec<_> = best.into_values().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.updated_at));
        v.truncate(limit);
        v
    }

    /// Number of files and total bytes of the cache folder.
    pub fn usage(&self) -> (usize, u64) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return (0, 0);
        };
        rd.flatten()
            .filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("json"))
            .filter_map(|f| f.metadata().ok())
            .fold((0, 0), |(n, s), m| (n + 1, s + m.len()))
    }

    /// Removes every cached song from the cache folder.
    pub fn clear(&self) -> usize {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return 0;
        };
        rd.flatten()
            .filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("json"))
            .filter(|f| std::fs::remove_file(f.path()).is_ok())
            .count()
    }

    /// Deletes the oldest files while the folder exceeds its size limit.
    pub fn trim(&self) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, u64, SystemTime)> = rd
            .flatten()
            .filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("json"))
            .filter_map(|f| {
                let m = f.metadata().ok()?;
                Some((
                    f.path(),
                    m.len(),
                    m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total <= self.max_bytes {
            return;
        }
        files.sort_by_key(|f| f.2);
        for (path, len, _) in files {
            if total <= self.max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

/// Parses a cache file of the original application.
fn parse_legacy_entry(text: &str) -> Option<CacheEntry> {
    let v: Value = serde_json::from_str(text).ok()?;
    let provider = ProviderId::from_legacy(v.get("Source")?.as_i64()?)?;
    let song_id = v.get("SongId")?.as_str()?.to_owned();
    let sv = v.get("SongVo").filter(|s| !s.is_null())?;
    let lv = v.get("LyricVo").filter(|s| !s.is_null())?;
    let s = |o: &Value, k: &str| {
        o.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let n = |o: &Value, k: &str| o.get(k).and_then(Value::as_i64).unwrap_or_default();
    let artists = sv
        .get("Singer")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let song = Song {
        provider: provider.clone(),
        id: s(sv, "Id"),
        display_id: s(sv, "DisplayId"),
        name: s(sv, "Name"),
        artists,
        album: s(sv, "Album"),
        cover_url: s(sv, "Pics"),
        duration_ms: n(sv, "Duration"),
        publish_date: s(sv, "PublishDate"),
        isrc: None,
    };
    let lyrics = Lyrics {
        provider: provider.clone(),
        original: s(lv, "Lyric"),
        translation: s(lv, "TranslateLyric"),
        transliteration: s(lv, "TransliterationLyric"),
        duration_ms: n(lv, "Duration"),
    };
    let updated_at = v
        .get("UpdatedAt")
        .and_then(Value::as_str)
        .and_then(|t| {
            chrono::NaiveDateTime::parse_from_str(&t[..t.len().min(19)], "%Y-%m-%dT%H:%M:%S").ok()
        })
        .map(|d| d.and_utc().timestamp_millis())
        .unwrap_or(0);
    Some(CacheEntry {
        provider,
        song_id,
        index: n(&v, "Index").max(0) as usize,
        song,
        lyrics,
        verbatim: v.get("IsVerbatim").and_then(Value::as_bool)?,
        song_link: v
            .get("SongLink")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> CacheEntry {
        let song = Song {
            provider: ProviderId::QQ,
            id: "1".into(),
            display_id: id.into(),
            name: "n".into(),
            artists: vec!["a".into()],
            album: String::new(),
            cover_url: String::new(),
            duration_ms: 1000,
            publish_date: String::new(),
            isrc: None,
        };
        CacheEntry {
            provider: ProviderId::QQ,
            song_id: id.into(),
            index: 1,
            lyrics: Lyrics {
                provider: ProviderId::QQ,
                original: "[00:01.000]x".into(),
                ..Default::default()
            },
            song,
            verbatim: false,
            song_link: None,
            updated_at: 0,
        }
    }

    #[test]
    fn save_load_and_keep_link() {
        let dir = tempfile::tempdir().unwrap();
        let c = DiskCache::new(dir.path(), 128);
        let mut e = entry("mid1");
        e.song_link = Some("http://link".into());
        c.save(e).unwrap();
        c.save(entry("mid1")).unwrap();
        let back = c.load(&ProviderId::QQ, "mid1", false).unwrap();
        assert_eq!(back.song_link.as_deref(), Some("http://link"));
        assert!(c.load(&ProviderId::QQ, "mid1", true).is_none());
        assert_eq!(c.load_recent(false, 10).len(), 1);
        assert!(c.delete(&ProviderId::QQ, "mid1"));
        assert!(c.find(&ProviderId::QQ, "mid1").is_none());
    }

    #[test]
    fn reads_legacy_files() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = r#"{"Source":0,"SongId":"123","Index":2,"SongVo":{"Id":"123","DisplayId":"123","Name":"晴天","Singer":["周杰伦"],"Album":"叶惠美","Pics":"http://p","Duration":269000,"PublishDate":"2003-07-31"},"LyricVo":{"SearchSource":0,"Lyric":"[00:01.000]x","TranslateLyric":"","TransliterationLyric":"","Duration":269000},"IsVerbatim":false,"SongLink":null,"UpdatedAt":"2025-01-02T03:04:05.123+08:00"}"#;
        std::fs::write(
            dir.path().join("NET_EASE_MUSIC_123.json"),
            format!("\u{feff}{legacy}"),
        )
        .unwrap();
        let c = DiskCache::new(dir.path().join("new"), 128)
            .with_legacy_dirs([dir.path().to_path_buf()]);
        let e = c.load(&ProviderId::NETEASE, "123", false).unwrap();
        assert_eq!(e.song.name, "晴天");
        assert_eq!(e.song.artists, vec!["周杰伦"]);
        assert_eq!(e.index, 2);
        assert!(e.updated_at > 0);
        assert_eq!(c.load_recent(false, 10).len(), 1);
    }
}
