//! Application settings, stored as a TOML file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::lyric::{DEFAULT_LRC_FORMAT, DEFAULT_SRT_FORMAT, RenderOptions};
use crate::model::*;
use crate::provider::{Credentials, ProviderId};

/// Environment variable that makes the app portable: config, cache and logs go under this directory.
pub const DATA_DIR_ENV: &str = "LYRICBRIDGE_DATA_DIR";
pub const CONFIG_FILE_NAME: &str = "config.toml";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub search: SearchSettings,
    pub lyrics: LyricSettings,
    pub output: OutputSettings,
    pub cache: CacheSettings,
    pub network: NetworkSettings,
    pub translate: TranslateSettings,
    /// Per-provider settings keyed by provider id.
    pub providers: BTreeMap<String, ProviderSettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// UI language: `zh-CN`, `zh-TW` or `en-US`.
    pub language: String,
    pub theme: ThemeMode,
    /// Seed color of the Material 3 color scheme, `#RRGGBB`.
    pub seed_color: String,
    /// Keyword search across every provider.
    pub aggregated_search: bool,
    pub auto_read_clipboard: bool,
    pub auto_check_update: bool,
    pub confirm_before_exit: bool,
    pub enable_file_logging: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: "zh-CN".into(),
            theme: ThemeMode::System,
            seed_color: "#6750A4".into(),
            aggregated_search: false,
            auto_read_clipboard: false,
            auto_check_update: true,
            confirm_before_exit: true,
            enable_file_logging: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    pub provider: ProviderId,
    pub kind: SearchKind,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            provider: ProviderId::NETEASE,
            kind: SearchKind::Song,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricSettings {
    pub kinds: Vec<LyricKind>,
    pub layout: LyricLayout,
    pub merge_separator: String,
    pub format: OutputFormat,
    pub lrc_timestamp_format: String,
    pub srt_timestamp_format: String,
    pub dot: DotType,
    pub verbatim: VerbatimMode,
    pub ignore_empty: bool,
    pub chinese: ChineseConvert,
    pub lost_rule: TransLostRule,
    pub match_tolerance_ms: i64,
    pub separate_isolated: bool,
}

impl Default for LyricSettings {
    fn default() -> Self {
        let r = RenderOptions::default();
        Self {
            kinds: r.kinds,
            layout: r.layout,
            merge_separator: r.merge_separator,
            format: OutputFormat::Srt,
            lrc_timestamp_format: DEFAULT_LRC_FORMAT.into(),
            srt_timestamp_format: DEFAULT_SRT_FORMAT.into(),
            dot: r.dot,
            verbatim: r.verbatim,
            ignore_empty: r.ignore_empty,
            chinese: r.chinese,
            lost_rule: r.lost_rule,
            match_tolerance_ms: r.match_tolerance_ms,
            separate_isolated: r.separate_isolated,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    pub encoding: OutputEncoding,
    pub line_ending: LineEnding,
    /// File name template: `${index}`, `${id}`, `${name}`, `${singer}`, `${album}`, `$fillLength(text,pad,len)`.
    pub file_name_template: String,
    pub singer_separator: String,
    /// Maximum artists in file names; `-1` means no limit.
    pub singer_limit: i32,
    pub conflict: FileConflict,
    /// Suffix for [`FileConflict::AppendNumber`]; `{n}` is the number.
    pub conflict_suffix: String,
    /// Output folder; the user's Downloads folder by default.
    pub folder: String,
    /// Also download the cover and the audio when saving.
    pub download_cover_and_audio: bool,
    /// Skip instrumental tracks when saving.
    pub skip_pure_music: bool,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            encoding: OutputEncoding::Utf8,
            line_ending: LineEnding::Native,
            file_name_template: "${name} - ${singer}".into(),
            singer_separator: ",".into(),
            singer_limit: -1,
            conflict: FileConflict::Overwrite,
            conflict_suffix: " ({n})".into(),
            folder: default_output_folder(),
            download_cover_and_audio: false,
            skip_pure_music: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheSettings {
    /// Song cache folder; empty means `<data dir>/cache`.
    pub folder: String,
    pub max_size_mb: u32,
    /// Songs restored into the download manager at startup.
    pub startup_load_limit: u32,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            folder: String::new(),
            max_size_mb: 128,
            startup_load_limit: 500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    pub proxy_mode: ProxyMode,
    pub proxy_host: String,
    pub proxy_port: u16,
    pub proxy_username: String,
    pub proxy_password: String,
    pub timeout_secs: u64,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            proxy_mode: ProxyMode::System,
            proxy_host: String::new(),
            proxy_port: 80,
            proxy_username: String::new(),
            proxy_password: String::new(),
            timeout_secs: 30,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateSettings {
    pub baidu_app_id: String,
    pub baidu_secret: String,
    pub caiyun_token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderSettings {
    pub credentials: Credentials,
}

impl Settings {
    pub fn render_options(&self) -> RenderOptions {
        let l = &self.lyrics;
        RenderOptions {
            format: l.format,
            lrc_timestamp_format: l.lrc_timestamp_format.clone(),
            srt_timestamp_format: l.srt_timestamp_format.clone(),
            dot: l.dot,
            verbatim: l.verbatim,
            layout: l.layout,
            merge_separator: l.merge_separator.clone(),
            separate_isolated: l.separate_isolated,
            kinds: l.kinds.clone(),
            ignore_empty: l.ignore_empty,
            lost_rule: l.lost_rule,
            match_tolerance_ms: l.match_tolerance_ms,
            chinese: l.chinese,
        }
    }

    pub fn credentials(&self, provider: &ProviderId) -> Credentials {
        self.providers
            .get(provider.as_str())
            .map(|p| p.credentials.clone())
            .unwrap_or_default()
    }

    pub fn credentials_mut(&mut self, provider: &ProviderId) -> &mut Credentials {
        &mut self
            .providers
            .entry(provider.as_str().to_owned())
            .or_default()
            .credentials
    }

    pub fn set_credential(&mut self, provider: &ProviderId, key: &str, value: impl Into<String>) {
        let value = value.into();
        let creds = self.credentials_mut(provider);
        if value.is_empty() {
            creds.remove(key);
        } else {
            creds.insert(key.to_owned(), value);
        }
    }

    /// Clamps values into their valid ranges.
    pub fn sanitize(&mut self) {
        if self.output.conflict_suffix.is_empty() {
            self.output.conflict_suffix = " ({n})".into();
        }
        if self.output.folder.trim().is_empty() {
            self.output.folder = default_output_folder();
        }
        if self.network.proxy_port == 0 {
            self.network.proxy_port = 80;
        }
        self.cache.max_size_mb = self.cache.max_size_mb.clamp(1, 2048);
        self.cache.startup_load_limit = self.cache.startup_load_limit.min(5000);
        if self.output.singer_limit < -1 {
            self.output.singer_limit = -1;
        }
        if self.network.timeout_secs == 0 {
            self.network.timeout_secs = 30;
        }
        if !matches!(self.general.language.as_str(), "zh-CN" | "zh-TW" | "en-US") {
            self.general.language = "zh-CN".into();
        }
    }
}

/// Where LyricBridge keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub default_cache_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl AppPaths {
    /// `$LYRICBRIDGE_DATA_DIR`, otherwise the platform config directory (`~/.config/lyricbridge`,
    /// `%APPDATA%\lyricbridge`, `~/Library/Application Support/lyricbridge`).
    pub fn detect() -> Self {
        let data_dir = std::env::var_os(DATA_DIR_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| directories::BaseDirs::new().map(|b| b.config_dir().join("lyricbridge")))
            .unwrap_or_else(|| PathBuf::from(".lyricbridge"));
        Self::in_dir(data_dir)
    }

    pub fn in_dir(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            config_file: data_dir.join(CONFIG_FILE_NAME),
            default_cache_dir: data_dir.join("cache"),
            log_dir: data_dir.join("logs"),
            data_dir,
        }
    }

    pub fn cache_dir(&self, settings: &Settings) -> PathBuf {
        if settings.cache.folder.trim().is_empty() {
            self.default_cache_dir.clone()
        } else {
            PathBuf::from(settings.cache.folder.trim())
        }
    }
}

/// The user's Downloads folder (or the home folder), where lyrics are saved by default.
pub fn default_output_folder() -> String {
    directories::UserDirs::new()
        .and_then(|u| {
            u.download_dir()
                .map(Path::to_path_buf)
                .or_else(|| Some(u.home_dir().join("Downloads")))
        })
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

/// Loads `config.toml`, or the default settings when it does not exist yet.
pub fn load_or_init(paths: &AppPaths) -> Result<Settings> {
    if !paths.config_file.exists() {
        let mut settings = Settings::default();
        settings.sanitize();
        return Ok(settings);
    }
    let text = std::fs::read_to_string(&paths.config_file)?;
    let mut settings: Settings = toml::from_str(&text)
        .map_err(|e| Error::Config(format!("{}: {e}", paths.config_file.display())))?;
    settings.sanitize();
    Ok(settings)
}

/// Writes `config.toml` atomically.
pub fn save(paths: &AppPaths, settings: &Settings) -> Result<()> {
    std::fs::create_dir_all(&paths.data_dir)?;
    let text = toml::to_string_pretty(settings).map_err(|e| Error::Config(e.to_string()))?;
    crate::storage::write_atomic(&paths.config_file, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::CRED_COOKIE;

    #[test]
    fn toml_round_trip_and_partial_files_keep_defaults() {
        let mut s = Settings::default();
        s.lyrics.layout = LyricLayout::Merge;
        s.set_credential(&ProviderId::QQ, CRED_COOKIE, "uin=1; qm_keyst=2");
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back, s);

        let partial: Settings = toml::from_str("[lyrics]\nlayout = \"isolated\"\n").unwrap();
        assert_eq!(partial.lyrics.layout, LyricLayout::Isolated);
        assert_eq!(partial.output.file_name_template, "${name} - ${singer}");
    }

    #[test]
    fn load_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::in_dir(dir.path());
        let mut s = Settings::default();
        s.general.theme = ThemeMode::Dark;
        save(&paths, &s).unwrap();
        let loaded = load_or_init(&paths).unwrap();
        assert_eq!(loaded.general.theme, ThemeMode::Dark);
        assert_eq!(loaded.lyrics.format, OutputFormat::Srt);
        assert!(!loaded.output.folder.is_empty(), "defaults to Downloads");
    }
}
