//! Caches: an in-memory cache for the process lifetime and an on-disk cache with one JSON file per song.
//!
//! The disk cache also reads the original application's files (`NET_EASE_MUSIC_123.json`, PascalCase keys,
//! sources as integers), so the download manager can restore songs searched with the old app.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dashmap::DashMap;
use serde::{Deserialize, Serialize};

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
}

impl DiskCache {
    pub fn new(dir: impl Into<PathBuf>, max_size_mb: u32) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: u64::from(max_size_mb.max(1)) * 1024 * 1024,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, provider: &ProviderId, song_id: &str) -> PathBuf {
        self.dir
            .join(format!("{}_{}.json", provider, safe_filename(song_id)))
    }

    fn read_file(path: &Path) -> Option<CacheEntry> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str::<CacheEntry>(text.trim_start_matches('\u{feff}')).ok()
    }

    /// Loads a cached song whose lyrics match the requested word-timing mode.
    pub fn load(&self, provider: &ProviderId, song_id: &str, verbatim: bool) -> Option<CacheEntry> {
        self.find(provider, song_id)
            .filter(|e| e.verbatim == verbatim)
    }

    /// Loads a cached song regardless of its word-timing mode.
    pub fn find(&self, provider: &ProviderId, song_id: &str) -> Option<CacheEntry> {
        let path = self.path_for(provider, song_id);
        path.is_file().then(|| Self::read_file(&path)).flatten()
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

    /// Deletes the cache file of a song.
    pub fn delete(&self, provider: &ProviderId, song_id: &str) -> bool {
        std::fs::remove_file(self.path_for(provider, song_id)).is_ok()
    }

    /// The most recently updated songs, newest first, one per (provider, id).
    pub fn load_recent(&self, verbatim: bool, limit: usize) -> Vec<CacheEntry> {
        let mut best: HashMap<(ProviderId, String), CacheEntry> = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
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
}
