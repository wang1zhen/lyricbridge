//! The application engine shared by the CLI and the GUI: settings, providers, caches, searching, rendering
//! and saving. Port of `SearchService` plus the glue of the original view models.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::cache::{CacheEntry, DiskCache, MemoryCache};
use crate::error::{Error, Result};
use crate::lyric::{self, RenderOptions, Translator, normalize};
use crate::model::{Lyrics, SearchKind, SearchResults, Song, SongRef, VerbatimMode};
use crate::provider::{
    InputTarget, LoginStatus, ProviderId, ProviderRegistry, RequestCx, resolve_input_offline,
};
use crate::settings::{self, AppPaths, Settings};
use crate::storage;
use crate::translate::{TranslationCache, configured_translator};

/// A song with its lyrics, as shown in the preview and the download manager (原 SaveVo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongItem {
    /// 1-based position in the search that produced it (`${index}` in file names).
    pub index: usize,
    pub song: Song,
    pub lyrics: Lyrics,
    /// Loaded from the disk cache instead of the network.
    #[serde(default)]
    pub from_cache: bool,
}

impl SongItem {
    pub fn key(&self) -> (ProviderId, String) {
        (self.song.provider.clone(), self.song.display_id.clone())
    }
}

/// One requested song and what happened to it.
#[derive(Debug)]
pub struct FetchOutcome {
    pub target: SongTarget,
    pub result: Result<SongItem>,
}

/// A song to fetch: provider, display id and its position in the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongTarget {
    pub provider: ProviderId,
    pub display_id: String,
    pub index: usize,
    /// The text the user typed that led to this song.
    pub query: String,
}

/// Files written for one song.
#[derive(Debug, Clone, Default)]
pub struct SaveOutcome {
    pub lyric_files: Vec<PathBuf>,
    pub cover: Option<PathBuf>,
    pub audio: Option<PathBuf>,
    /// Errors of the optional cover / audio downloads.
    pub extra_errors: Vec<String>,
}

pub struct Engine {
    pub registry: ProviderRegistry,
    pub paths: AppPaths,
    settings: RwLock<Settings>,
    http: RwLock<reqwest::Client>,
    pub memory: MemoryCache,
    disk: RwLock<DiskCache>,
    translations: Arc<TranslationCache>,
}

impl Engine {
    pub fn new(
        registry: ProviderRegistry,
        paths: AppPaths,
        mut settings: Settings,
    ) -> Result<Arc<Self>> {
        settings.sanitize();
        let http = crate::http::build_client(&settings.network).or_else(|e| {
            tracing::warn!("{e}; falling back to the system proxy");
            crate::http::build_client(&Default::default())
        })?;
        let disk = Self::make_disk(&paths, &settings);
        let engine = Arc::new(Self {
            registry,
            paths,
            settings: RwLock::new(settings),
            http: RwLock::new(http),
            memory: MemoryCache::default(),
            disk: RwLock::new(disk),
            translations: Arc::default(),
        });
        engine.init_provider_credentials();
        Ok(engine)
    }

    fn make_disk(paths: &AppPaths, settings: &Settings) -> DiskCache {
        let legacy = settings::legacy_data_dir()
            .map(|d| d.join("cache"))
            .into_iter();
        DiskCache::new(paths.cache_dir(settings), settings.cache.max_size_mb)
            .with_legacy_dirs(legacy)
    }

    /// Lets providers create credentials they need (Soda's device id) and saves them.
    fn init_provider_credentials(&self) {
        let mut changed = false;
        {
            let mut s = self.settings.write();
            for p in self.registry.all() {
                changed |= p.init_credentials(s.credentials_mut(p.id()));
            }
        }
        if changed && let Err(e) = self.save_settings() {
            tracing::warn!("could not save provider credentials: {e}");
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    /// Changes settings in memory; rebuilds the HTTP client and the cache when their settings changed.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let (net_changed, cache_changed, s) = {
            let mut s = self.settings.write();
            let before = s.clone();
            f(&mut s);
            s.sanitize();
            (
                before.network != s.network,
                before.cache != s.cache,
                s.clone(),
            )
        };
        if net_changed {
            match crate::http::build_client(&s.network) {
                Ok(c) => *self.http.write() = c,
                Err(e) => tracing::warn!("{e}"),
            }
        }
        if cache_changed {
            *self.disk.write() = Self::make_disk(&self.paths, &s);
        }
    }

    pub fn save_settings(&self) -> Result<()> {
        settings::save(&self.paths, &self.settings.read())
    }

    pub fn http(&self) -> reqwest::Client {
        self.http.read().clone()
    }

    pub fn disk(&self) -> DiskCache {
        self.disk.read().clone()
    }

    pub fn request_cx(&self, provider: &ProviderId) -> RequestCx {
        RequestCx::new(self.http(), self.settings.read().credentials(provider))
    }

    fn verbatim(&self) -> bool {
        self.settings.read().lyrics.verbatim != VerbatimMode::Off
    }

    pub fn translator(&self) -> Option<Arc<dyn Translator>> {
        configured_translator(
            &self.http(),
            &self.settings.read().translate,
            self.translations.clone(),
        )
    }

    // ----- input -----------------------------------------------------------------------------------------

    /// Splits the search text: a folder gives the file names (without extension) that are valid ids; otherwise
    /// the text is split on commas.
    pub fn split_inputs(&self, text: &str, provider: &ProviderId, kind: SearchKind) -> Vec<String> {
        let text = text.trim();
        let dir = Path::new(text);
        if !text.is_empty() && dir.is_dir() {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_file())
                .filter_map(|e| {
                    e.path()
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                })
                .filter(|n| resolve_input_offline(self.registry.all(), n, provider, kind).is_ok())
                .collect();
            names.sort();
            return names;
        }
        text.split([',', '，', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// Resolves every input and expands albums and playlists into songs.
    pub async fn resolve_songs(
        &self,
        text: &str,
        provider: &ProviderId,
        kind: SearchKind,
    ) -> Result<Vec<SongTarget>> {
        let inputs = self.split_inputs(text, provider, kind);
        if inputs.is_empty() {
            return Err(Error::InputEmpty);
        }
        let http = self.http();
        let mut out: Vec<SongTarget> = Vec::new();
        for input in inputs {
            let target = self
                .registry
                .resolve_input(&http, &input, provider, kind)
                .await?;
            for display_id in self.expand(&target).await? {
                out.push(SongTarget {
                    provider: target.provider.clone(),
                    display_id,
                    index: out.len() + 1,
                    query: target.query.clone(),
                });
            }
        }
        Ok(out)
    }

    /// Display ids of the songs an input stands for.
    pub async fn expand(&self, target: &InputTarget) -> Result<Vec<String>> {
        let p = self.registry.require(&target.provider)?;
        let cx = self.request_cx(&target.provider);
        let key = (target.provider.clone(), target.id.clone());
        match target.kind {
            SearchKind::Song => Ok(vec![target.id.clone()]),
            SearchKind::Album => {
                let album = match self.memory.albums.get(&key) {
                    Some(a) => a.clone(),
                    None => {
                        let a = p.album(&cx, &target.id).await?;
                        self.memory.albums.insert(key, a.clone());
                        a
                    }
                };
                Ok(album.songs.into_iter().map(|s| s.display_id).collect())
            }
            SearchKind::Playlist => {
                let pl = match self.memory.playlists.get(&key) {
                    Some(a) => a.clone(),
                    None => {
                        let a = p.playlist(&cx, &target.id).await?;
                        self.memory.playlists.insert(key, a.clone());
                        a
                    }
                };
                Ok(pl.songs.into_iter().map(|s| s.display_id).collect())
            }
        }
    }

    // ----- songs and lyrics --------------------------------------------------------------------------------

    /// Fetches songs and lyrics, from the disk cache when possible. Results keep the request order.
    pub async fn fetch_songs(&self, targets: &[SongTarget]) -> Vec<FetchOutcome> {
        let verbatim = self.verbatim();
        let disk = self.disk();
        let mut results: Vec<Option<Result<SongItem>>> = (0..targets.len()).map(|_| None).collect();

        let mut by_provider: HashMap<ProviderId, Vec<usize>> = HashMap::new();
        for (i, t) in targets.iter().enumerate() {
            if let Some(e) = disk.load(&t.provider, &t.display_id, verbatim) {
                results[i] = Some(Ok(SongItem {
                    index: t.index,
                    song: e.song,
                    lyrics: e.lyrics,
                    from_cache: true,
                }));
            } else {
                by_provider.entry(t.provider.clone()).or_default().push(i);
            }
        }

        for (provider, idxs) in by_provider {
            let ids: Vec<String> = idxs
                .iter()
                .map(|&i| targets[i].display_id.clone())
                .collect();
            let songs = match self.songs(&provider, &ids).await {
                Ok(s) => s,
                Err(e) => {
                    let msg = e.to_string();
                    for &i in &idxs {
                        results[i] = Some(Err(clone_error(&e, &msg)));
                    }
                    continue;
                }
            };
            let mut by_id: HashMap<String, Result<Song>> = songs.into_iter().collect();
            for &i in &idxs {
                let t = &targets[i];
                let song = by_id
                    .remove(&t.display_id)
                    .unwrap_or(Err(Error::SongNotExist));
                let item = match song {
                    Ok(song) => match self.lyrics(&song, verbatim).await {
                        Ok(lyrics) => {
                            let item = SongItem {
                                index: t.index,
                                song,
                                lyrics,
                                from_cache: false,
                            };
                            let entry = CacheEntry {
                                provider: provider.clone(),
                                song_id: t.display_id.clone(),
                                index: t.index,
                                song: item.song.clone(),
                                lyrics: item.lyrics.clone(),
                                verbatim,
                                song_link: None,
                                updated_at: 0,
                            };
                            if let Err(e) = disk.save(entry) {
                                tracing::warn!("cache save failed: {e}");
                            }
                            Ok(item)
                        }
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e),
                };
                results[i] = Some(item);
            }
        }

        targets
            .iter()
            .cloned()
            .zip(results)
            .map(|(target, r)| FetchOutcome {
                target,
                result: r.unwrap_or(Err(Error::SongNotExist)),
            })
            .collect()
    }

    /// Song details through the memory cache.
    pub async fn songs(
        &self,
        provider: &ProviderId,
        ids: &[String],
    ) -> Result<Vec<(String, Result<Song>)>> {
        let p = self.registry.require(provider)?;
        let mut out: Vec<(String, Result<Song>)> = Vec::new();
        let mut missing = Vec::new();
        for id in ids {
            if let Some(s) = self.memory.songs.get(&(provider.clone(), id.clone())) {
                out.push((id.clone(), Ok(s.clone())));
            } else if !missing.contains(id) {
                missing.push(id.clone());
            }
        }
        if !missing.is_empty() {
            for (id, r) in p.songs(&self.request_cx(provider), &missing).await? {
                if let Ok(s) = &r {
                    self.memory
                        .songs
                        .insert((provider.clone(), id.clone()), s.clone());
                }
                out.push((id, r));
            }
        }
        Ok(out)
    }

    /// Normalized lyrics through the memory cache.
    pub async fn lyrics(&self, song: &Song, verbatim: bool) -> Result<Lyrics> {
        let key = (song.provider.clone(), song.display_id.clone(), verbatim);
        if let Some(l) = self.memory.lyrics.get(&key) {
            return Ok(l.clone());
        }
        let p = self.registry.require(&song.provider)?;
        let raw = p
            .lyrics(&self.request_cx(&song.provider), song, verbatim)
            .await?;
        let lyrics = normalize::normalize(song.provider.clone(), &raw, song.duration_ms, verbatim);
        self.memory.lyrics.insert(key, lyrics.clone());
        Ok(lyrics)
    }

    /// Direct audio link, cached in memory and on disk.
    pub async fn song_link(&self, song: &SongRef) -> Result<String> {
        let key = (song.provider.clone(), song.display_id.clone());
        if let Some(l) = self.memory.links.get(&key) {
            return Ok(l.clone());
        }
        let disk = self.disk();
        if let Some(link) = disk
            .find(&song.provider, &song.display_id)
            .and_then(|e| e.song_link)
        {
            self.memory.links.insert(key, link.clone());
            return Ok(link);
        }
        let p = self.registry.require(&song.provider)?;
        let link = p.song_link(&self.request_cx(&song.provider), song).await?;
        if link.trim().is_empty() {
            return Err(Error::Unsupported("song link"));
        }
        self.memory.links.insert(key, link.clone());
        let _ = disk.update_song_link(&song.provider, &song.display_id, &link);
        Ok(link)
    }

    /// Keyword search on one provider, or on every provider that supports `kind` when `aggregated`.
    pub async fn search(
        &self,
        keyword: &str,
        provider: &ProviderId,
        kind: SearchKind,
        aggregated: bool,
    ) -> Result<Vec<SearchResults>> {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Err(Error::InputEmpty);
        }
        let mut out = Vec::new();
        if aggregated {
            for p in self.registry.all() {
                if !p.descriptor().capabilities.supports_search(kind) {
                    continue;
                }
                match self.search_one(p.id(), keyword, kind).await {
                    Ok(r) => out.push(r),
                    Err(e) => tracing::warn!("aggregated search skipped {}: {e}", p.id()),
                }
            }
        } else {
            out.push(self.search_one(provider, keyword, kind).await?);
        }
        out.retain(|r| !r.items.is_empty());
        if out.is_empty() {
            return Err(Error::SearchResultEmpty);
        }
        Ok(out)
    }

    async fn search_one(
        &self,
        provider: &ProviderId,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        let p = self.registry.require(provider)?;
        if !p.descriptor().capabilities.supports_search(kind) {
            return Err(if kind == SearchKind::Song {
                Error::Unsupported("search")
            } else {
                Error::SearchSongOnly
            });
        }
        let key = (provider.clone(), kind, keyword.to_owned());
        if let Some(r) = self.memory.searches.get(&key) {
            return Ok(r.clone());
        }
        let r = p.search(&self.request_cx(provider), keyword, kind).await?;
        self.memory.searches.insert(key, r.clone());
        Ok(r)
    }

    pub async fn check_login(&self, provider: &ProviderId) -> LoginStatus {
        let Some(p) = self.registry.get(provider) else {
            return LoginStatus::Unknown {
                reason: format!("unknown provider {provider}"),
            };
        };
        let cx = self.request_cx(provider);
        if let Some(status) = crate::login::inspect(cx.cookie(), &p.descriptor().auth) {
            return status;
        }
        p.check_login(&cx)
            .await
            .unwrap_or_else(|e| LoginStatus::Unknown {
                reason: e.to_string(),
            })
    }

    // ----- rendering and saving ------------------------------------------------------------------------------

    pub fn render_options(&self) -> RenderOptions {
        self.settings.read().render_options()
    }

    /// Renders with machine translation when it is configured and needed.
    pub async fn render(&self, lyrics: &Lyrics, opts: &RenderOptions) -> Result<Vec<String>> {
        let translator = self.translator();
        lyric::render(lyrics, opts, translator.as_deref()).await
    }

    /// Saves one song's lyrics (or `edited` text instead of rendering) into `folder`, plus the cover and audio
    /// when that setting is on.
    pub async fn save_song(
        &self,
        item: &SongItem,
        folder: &Path,
        edited: Option<&str>,
    ) -> Result<SaveOutcome> {
        let settings = self.settings();
        if edited.is_none()
            && let Some(reason) = storage::skip_reason(&item.lyrics, &settings)
        {
            return Err(reason);
        }
        let documents = match edited {
            Some(text) => vec![text.to_owned()],
            None => {
                self.render(&item.lyrics, &settings.render_options())
                    .await?
            }
        };
        if documents.is_empty() {
            return Err(Error::LyricNotExist);
        }
        let stem = storage::output_stem(&item.song, item.index, &settings.output);
        let mut outcome = SaveOutcome {
            lyric_files: storage::write_lyric_files(folder, &stem, &documents, &settings)?,
            ..Default::default()
        };

        if settings.output.download_cover_and_audio {
            let http = self.http();
            match storage::download_cover(&http, &item.song, folder, &stem, &settings).await {
                Ok(p) => outcome.cover = Some(p),
                Err(e) => outcome.extra_errors.push(format!("cover: {e}")),
            }
            match self.song_link(&item.song.song_ref()).await {
                Ok(link) => {
                    match storage::download_audio(&http, &link, folder, &stem, &settings).await {
                        Ok(p) => outcome.audio = Some(p),
                        Err(e) => outcome.extra_errors.push(format!("audio: {e}")),
                    }
                }
                Err(e) => outcome.extra_errors.push(format!("audio: {e}")),
            }
        }
        Ok(outcome)
    }

    /// The remembered output folder, when it exists.
    pub fn output_folder(&self) -> Option<PathBuf> {
        let f = self.settings.read().output.folder.trim().to_owned();
        (!f.is_empty()).then(|| PathBuf::from(f))
    }

    /// Songs restored into the download manager at startup.
    pub fn load_recent(&self) -> Vec<SongItem> {
        let limit = self.settings.read().cache.startup_load_limit as usize;
        self.disk()
            .load_recent(self.verbatim(), limit)
            .into_iter()
            .map(|e| SongItem {
                index: e.index.max(1),
                song: e.song,
                lyrics: e.lyrics,
                from_cache: true,
            })
            .collect()
    }
}

fn clone_error(e: &Error, msg: &str) -> Error {
    match e {
        Error::NeedLogin => Error::NeedLogin,
        Error::RateLimited => Error::RateLimited,
        Error::Network(s) => Error::Network(s.clone()),
        Error::Unsupported(s) => Error::Unsupported(s),
        Error::SongNotExist => Error::SongNotExist,
        _ => Error::Other(msg.to_owned()),
    }
}
