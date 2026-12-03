//! Local music: scan audio files, match them to online songs by their tags, and save lyrics beside them.
//! Port of `LocalAudioScanner`, `LocalSongMatcher` and `LocalLyricWriter`.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

use crate::engine::{Engine, SongItem};
use crate::error::{Error, Result};
use crate::model::{SearchItem, SearchKind, Song};
use crate::provider::{ProviderId, resolve_input_offline};
use crate::settings::Settings;
use crate::storage;

pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "m4a", "ogg", "wav"];

/// An audio file and its tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAudioFile {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    /// Why the tags could not be read (the file is still listed).
    pub error: Option<String>,
}

impl LocalAudioFile {
    /// Default search keyword: `title artist`.
    pub fn keyword(&self) -> String {
        format!("{} {}", self.title, self.artist).trim().to_owned()
    }
}

static TRACK_NO_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}\s*[-._]\s*").unwrap());
static NAME_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());

/// `01 - 周杰伦 - 园游会.mp3` → (`园游会`, `周杰伦`). Numeric titles such as `1984` are kept.
pub fn parse_file_name(path: &Path) -> (String, String) {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_owned())
        .unwrap_or_default();
    // Only strip a track number followed by a separator and more text (the .NET regex used a lookahead).
    let stem = match TRACK_NO_RE.find(&stem) {
        Some(m) if m.end() < stem.len() && !stem[m.end()..].starts_with(char::is_whitespace) => {
            stem[m.end()..].to_owned()
        }
        _ => stem,
    };
    let parts: Vec<&str> = NAME_SPLIT_RE.split(&stem).collect();
    if parts.len() == 2 {
        (parts[1].trim().to_owned(), parts[0].trim().to_owned())
    } else {
        (stem.clone(), String::new())
    }
}

/// Reads tags (read-only); missing title / artist come from the file name.
pub fn read_audio_file(path: &Path) -> LocalAudioFile {
    use lofty::prelude::*;
    let (fallback_title, fallback_artist) = parse_file_name(path);
    let mut file = LocalAudioFile {
        path: path.to_path_buf(),
        title: fallback_title,
        artist: fallback_artist,
        album: String::new(),
        duration_ms: 0,
        error: None,
    };
    match lofty::read_from_path(path) {
        Ok(tagged) => {
            file.duration_ms = tagged.properties().duration().as_millis() as i64;
            if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
                if let Some(t) = tag
                    .title()
                    .map(|t| t.trim().to_owned())
                    .filter(|t| !t.is_empty())
                {
                    file.title = t;
                }
                let artists: Vec<String> = tag
                    .get_strings(lofty::tag::ItemKey::TrackArtist)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !artists.is_empty() {
                    file.artist = artists.join(" / ");
                }
                if let Some(a) = tag.album() {
                    file.album = a.trim().to_owned();
                }
            }
        }
        Err(e) => file.error = Some(e.to_string()),
    }
    file
}

/// Lists audio files under `root` (sorted, symlinks skipped). Unreadable folders are reported in `issues`.
pub fn scan(
    root: &Path,
    recursive: bool,
    cancel: &dyn Fn() -> bool,
) -> (Vec<PathBuf>, Vec<String>) {
    let mut files = Vec::new();
    let mut issues = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        if cancel() {
            break;
        }
        let mut entries: Vec<PathBuf> = match std::fs::read_dir(&dir) {
            Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
            Err(e) => {
                issues.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        entries.sort();
        for path in entries {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if recursive {
                    pending.push(path);
                }
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
                files.push(path);
            }
        }
    }
    (files, issues)
}

/// A possible online match of a local file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub provider: ProviderId,
    pub display_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub score: i32,
    /// Exact title and artists and a consistent duration or album.
    pub reliable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MatchResult {
    pub candidates: Vec<Candidate>,
    pub warnings: Vec<String>,
}

impl MatchResult {
    /// The candidate to pick without asking: reliable and at least 10 points ahead of the next one.
    pub fn automatic(&self) -> Option<&Candidate> {
        let first = self.candidates.first()?;
        let ahead = self
            .candidates
            .get(1)
            .is_none_or(|second| first.score - second.score >= 10);
        (first.reliable && ahead).then_some(first)
    }
}

fn normalize(s: &str) -> String {
    s.nfkc()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

static ARTIST_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*(?:/|&|、|,|，|;|；| feat\.? | ft\.? )\s*").unwrap());

fn artist_set(s: &str) -> HashSet<String> {
    ARTIST_SPLIT_RE
        .split(s)
        .map(normalize)
        .filter(|x| !x.is_empty())
        .collect()
}

/// Scores an online song against a local file.
pub fn score(file: &LocalAudioFile, provider: &ProviderId, item: &SearchItem) -> Option<Candidate> {
    let SearchItem::Song {
        display_id,
        title,
        artists,
        album,
        duration_ms,
    } = item
    else {
        return None;
    };
    let t = normalize(&file.title);
    let other_t = normalize(title);
    let exact_title = !t.is_empty() && t == other_t;
    let mine = artist_set(&file.artist);
    let theirs: HashSet<String> = artists.iter().flat_map(|a| artist_set(a)).collect();
    let exact_artists = !mine.is_empty() && mine == theirs;
    let album_n = normalize(&file.album);
    let same_album = !album_n.is_empty() && album_n == normalize(album);
    let both = file.duration_ms > 0 && *duration_ms > 0;
    let diff = (file.duration_ms - duration_ms).abs();
    let close = both && diff <= 2000;
    let conflicting = both && diff > 5000;
    let score = if exact_title {
        55
    } else if !t.is_empty() && other_t.contains(&t) {
        20
    } else {
        0
    } + if exact_artists {
        30
    } else if !mine.is_disjoint(&theirs) {
        10
    } else {
        0
    } + if same_album { 5 } else { 0 }
        + if close { 10 } else { 0 };
    Some(Candidate {
        provider: provider.clone(),
        display_id: display_id.clone(),
        title: title.clone(),
        artist: artists.join(" / "),
        album: album.clone(),
        duration_ms: *duration_ms,
        score,
        reliable: exact_title && exact_artists && !conflicting && (close || same_album),
    })
}

fn rank(candidates: &[Candidate]) -> Vec<Candidate> {
    let mut best: HashMap<(ProviderId, String), Candidate> = HashMap::new();
    for c in candidates {
        let key = (c.provider.clone(), c.display_id.clone());
        if best.get(&key).is_none_or(|b| b.score < c.score) {
            best.insert(key, c.clone());
        }
    }
    let mut v: Vec<_> = best.into_values().collect();
    // Stable order for equal scores: by insertion in `candidates`.
    let order: HashMap<(ProviderId, String), usize> = candidates
        .iter()
        .enumerate()
        .rev()
        .map(|(i, c)| ((c.provider.clone(), c.display_id.clone()), i))
        .collect();
    v.sort_by(|a, b| {
        b.score.cmp(&a.score).then_with(|| {
            order[&(a.provider.clone(), a.display_id.clone())]
                .cmp(&order[&(b.provider.clone(), b.display_id.clone())])
        })
    });
    v
}

/// Matches local files with one sequential request queue (at least `interval` between two requests to the
/// same provider, two retries on transient errors).
pub struct Matcher {
    interval: Duration,
    queue: Mutex<HashMap<ProviderId, Instant>>,
}

impl Default for Matcher {
    fn default() -> Self {
        Self::new(Duration::from_millis(500))
    }
}

impl Matcher {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            queue: Mutex::new(HashMap::new()),
        }
    }

    async fn request<T, F, Fut>(&self, provider: &ProviderId, f: F) -> Result<T>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut last = self.queue.lock().await;
        let mut attempt = 0;
        loop {
            if let Some(t) = last.get(provider) {
                let elapsed = t.elapsed();
                if elapsed < self.interval {
                    tokio::time::sleep(self.interval - elapsed).await;
                }
            }
            let r = f().await;
            last.insert(provider.clone(), Instant::now());
            match r {
                Err(e) if attempt < 2 && e.is_transient() => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(attempt)).await;
                }
                other => return other,
            }
        }
    }

    /// Finds candidates for a file: the preferred provider first, then (with `fallback`) the others, stopping
    /// as soon as there is an automatic pick.
    pub async fn find(
        &self,
        engine: &Engine,
        file: &LocalAudioFile,
        keyword: &str,
        preferred: &ProviderId,
        fallback: bool,
        filename_is_id: bool,
    ) -> MatchResult {
        let mut providers = vec![preferred.clone()];
        if fallback && !filename_is_id {
            providers.extend(engine.registry.ids().filter(|p| *p != preferred).cloned());
        }
        let mut candidates = Vec::new();
        let mut warnings = Vec::new();
        for provider in providers {
            let r: Result<()> = async {
                if filename_is_id {
                    let stem = file
                        .path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let target = match resolve_input_offline(
                        engine.registry.all(),
                        &stem,
                        &provider,
                        SearchKind::Song,
                    )? {
                        crate::provider::link::Resolution::Target(t) => t,
                        _ => return Err(Error::InputIdIllegal(stem)),
                    };
                    let songs = self
                        .request(&provider, || {
                            engine.songs(&provider, std::slice::from_ref(&target.id))
                        })
                        .await?;
                    if let Some((_, Ok(song))) = songs.into_iter().next() {
                        candidates.push(candidate_from_song(&song));
                    }
                } else {
                    if keyword.trim().is_empty() {
                        return Ok(());
                    }
                    let results = self
                        .request(&provider, || {
                            engine.search(keyword, &provider, SearchKind::Song, false)
                        })
                        .await?;
                    for r in results {
                        for item in r.items.iter().take(20) {
                            if let Some(c) = score(file, &r.provider, item) {
                                candidates.push(c);
                            }
                        }
                    }
                }
                Ok(())
            }
            .await;
            if let Err(e) = r {
                warnings.push(format!("{provider}: {e}"));
            }
            let ranked = MatchResult {
                candidates: rank(&candidates),
                warnings: vec![],
            };
            if ranked.automatic().is_some() {
                break;
            }
        }
        MatchResult {
            candidates: rank(&candidates),
            warnings,
        }
    }

    /// Fetches the song and lyrics of a candidate.
    pub async fn lyrics(&self, engine: &Engine, candidate: &Candidate) -> Result<SongItem> {
        let songs = self
            .request(&candidate.provider, || {
                engine.songs(
                    &candidate.provider,
                    std::slice::from_ref(&candidate.display_id),
                )
            })
            .await?;
        let song = songs
            .into_iter()
            .next()
            .map(|(_, r)| r)
            .unwrap_or(Err(Error::SongNotExist))?;
        let verbatim = engine.settings().lyrics.verbatim != crate::model::VerbatimMode::Off;
        let lyrics = self
            .request(&candidate.provider, || engine.lyrics(&song, verbatim))
            .await?;
        if lyrics.is_empty() {
            return Err(Error::LyricNotExist);
        }
        Ok(SongItem {
            index: 1,
            song,
            lyrics,
            from_cache: false,
        })
    }
}

fn candidate_from_song(song: &Song) -> Candidate {
    Candidate {
        provider: song.provider.clone(),
        display_id: song.display_id.clone(),
        title: song.name.clone(),
        artist: song.artists.join(" / "),
        album: song.album.clone(),
        duration_ms: song.duration_ms,
        score: 100,
        reliable: true,
    }
}

/// Where local lyrics go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSaveOptions {
    pub scan_root: PathBuf,
    /// Used when `beside_audio` is false: the folder tree under the scan root is mirrored here.
    pub output_root: PathBuf,
    pub beside_audio: bool,
    pub overwrite: bool,
}

fn lexical_relative(root: &Path, path: &Path) -> Option<PathBuf> {
    let rel = path.strip_prefix(root).ok()?;
    if rel.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    Some(rel.to_path_buf())
}

/// Output path without extension for an audio file.
pub fn output_stem(audio: &Path, opts: &LocalSaveOptions) -> Result<PathBuf> {
    let root = std::path::absolute(&opts.scan_root)?;
    let audio_abs = std::path::absolute(audio)?;
    let rel = lexical_relative(&root, &audio_abs)
        .ok_or_else(|| Error::Other(crate::i18n::t("LocalScan.OutsideRoot")))?;
    let out = if opts.beside_audio {
        audio_abs
    } else {
        std::path::absolute(&opts.output_root)?.join(rel)
    };
    Ok(out.with_extension(""))
}

/// Whether lyrics already exist for an audio file (`stem.lrc` or `stem-N.lrc`).
pub fn has_existing_lyrics(
    audio: &Path,
    opts: &LocalSaveOptions,
    settings: &Settings,
) -> Result<bool> {
    let stem = output_stem(audio, opts)?;
    let Some(dir) = stem.parent() else {
        return Ok(false);
    };
    let name = stem
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = storage::lyric_extension(settings.lyrics.format);
    let re = Regex::new(&format!(
        "(?i)^{}(?:-\\d+)?\\.{}$",
        regex::escape(&name),
        ext
    ))
    .unwrap();
    Ok(std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .any(|e| re.is_match(&e.file_name().to_string_lossy()))
        })
        .unwrap_or(false))
}

/// Result of writing local lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteResult {
    Skipped,
    Written(Vec<PathBuf>),
}

/// The paths [`write_lyrics`] would write for `count` documents.
pub fn planned_paths(
    audio: &Path,
    opts: &LocalSaveOptions,
    settings: &Settings,
    count: usize,
) -> Result<Vec<PathBuf>> {
    let stem = output_stem(audio, opts)?;
    let ext = storage::lyric_extension(settings.lyrics.format);
    let s = stem.to_string_lossy();
    Ok((0..count)
        .map(|i| {
            if count > 1 {
                PathBuf::from(format!("{s}-{i}.{ext}"))
            } else {
                PathBuf::from(format!("{s}.{ext}"))
            }
        })
        .collect())
}

/// Writes rendered documents next to (or mirrored from) the audio file through temporary files.
pub fn write_lyrics(
    audio: &Path,
    documents: &[String],
    settings: &Settings,
    opts: &LocalSaveOptions,
) -> Result<WriteResult> {
    if !opts.overwrite && has_existing_lyrics(audio, opts, settings)? {
        return Ok(WriteResult::Skipped);
    }
    if documents.is_empty() || documents.iter().all(|d| d.trim().is_empty()) {
        return Err(Error::Other(crate::i18n::t("LocalScan.NoOutput")));
    }
    let paths = planned_paths(audio, opts, settings, documents.len())?;
    for (path, doc) in paths.iter().zip(documents) {
        let text = settings.output.line_ending.apply(doc);
        storage::write_atomic(path, &storage::encode(&text, settings.output.encoding))?;
    }
    Ok(WriteResult::Written(paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(
            parse_file_name(Path::new("01 - 周杰伦 - 园游会.mp3")),
            ("园游会".into(), "周杰伦".into())
        );
        assert_eq!(
            parse_file_name(Path::new("1984.mp3")),
            ("1984".into(), String::new())
        );
        assert_eq!(
            parse_file_name(Path::new("周杰伦 - 晴天 (Live).flac")),
            ("晴天 (Live)".into(), "周杰伦".into())
        );
    }

    fn file(title: &str, artist: &str, album: &str, dur: i64) -> LocalAudioFile {
        LocalAudioFile {
            path: "a.mp3".into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_ms: dur,
            error: None,
        }
    }

    fn song(title: &str, artists: &[&str], album: &str, dur: i64, id: &str) -> SearchItem {
        SearchItem::Song {
            display_id: id.into(),
            title: title.into(),
            artists: artists.iter().map(|s| s.to_string()).collect(),
            album: album.into(),
            duration_ms: dur,
        }
    }

    #[test]
    fn reliability() {
        let f = file("晴天", "周杰伦", "叶惠美", 269_000);
        let p = ProviderId::NETEASE;
        assert!(
            score(&f, &p, &song("晴天", &["周杰伦"], "叶惠美", 269_500, "1"))
                .unwrap()
                .reliable
        );
        assert!(
            !score(
                &f,
                &p,
                &song("晴天 (Live)", &["周杰伦"], "叶惠美", 269_000, "1")
            )
            .unwrap()
            .reliable
        );
        assert!(
            !score(&f, &p, &song("晴天", &["别人"], "叶惠美", 269_000, "1"))
                .unwrap()
                .reliable
        );
        let f2 = file("晴天", "周杰伦", "", 280_000);
        assert!(
            !score(&f2, &p, &song("晴天", &["周杰伦"], "", 255_000, "1"))
                .unwrap()
                .reliable
        );
    }

    #[test]
    fn ties_are_not_automatic() {
        let f = file("晴天", "周杰伦", "叶惠美", 269_000);
        let p = ProviderId::NETEASE;
        let a = score(&f, &p, &song("晴天", &["周杰伦"], "叶惠美", 269_000, "1")).unwrap();
        let b = score(&f, &p, &song("晴天", &["周杰伦"], "叶惠美", 269_000, "2")).unwrap();
        let r = MatchResult {
            candidates: rank(&[a.clone(), b]),
            warnings: vec![],
        };
        assert!(r.automatic().is_none());
        let r = MatchResult {
            candidates: rank(&[a]),
            warnings: vec![],
        };
        assert!(r.automatic().is_some());
    }

    #[test]
    fn writer_paths_and_skip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("music");
        std::fs::create_dir_all(root.join("album")).unwrap();
        let audio = root.join("album/01 - local.mp3");
        std::fs::write(&audio, b"").unwrap();
        let mut settings = Settings::default();
        settings.output.encoding = crate::model::OutputEncoding::Utf8Bom;
        settings.lyrics.format = crate::model::OutputFormat::Lrc;
        let opts = LocalSaveOptions {
            scan_root: root.clone(),
            output_root: dir.path().join("output"),
            beside_audio: false,
            overwrite: false,
        };
        let r = write_lyrics(&audio, &["[00:01.000]x".into()], &settings, &opts).unwrap();
        let expected = dir.path().join("output/album/01 - local.lrc");
        assert_eq!(r, WriteResult::Written(vec![expected.clone()]));
        assert!(
            std::fs::read(&expected)
                .unwrap()
                .starts_with(&[0xEF, 0xBB, 0xBF])
        );
        assert_eq!(
            write_lyrics(&audio, &["[00:01.000]x".into()], &settings, &opts).unwrap(),
            WriteResult::Skipped
        );

        settings.lyrics.format = crate::model::OutputFormat::Srt;
        let beside = LocalSaveOptions {
            beside_audio: true,
            ..opts.clone()
        };
        let r = write_lyrics(
            &audio,
            &["1\n00:00:01,000 --> 00:00:02,000\nx\n\n".into()],
            &settings,
            &beside,
        )
        .unwrap();
        assert_eq!(
            r,
            WriteResult::Written(vec![root.join("album/01 - local.srt")])
        );

        let outside = dir.path().join("other.mp3");
        assert!(write_lyrics(&outside, &["x".into()], &settings, &opts).is_err());
    }
}
