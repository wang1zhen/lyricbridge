//! Application settings: a TOML file, with a one-time import of the original application's JSON settings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::lyric::{DEFAULT_LRC_FORMAT, DEFAULT_SRT_FORMAT, RenderOptions};
use crate::model::*;
use crate::provider::{CRED_COOKIE, CRED_DEVICE_ID, Credentials, ProviderId};

/// Environment variable that makes the app portable: config, cache and logs go under this directory.
pub const DATA_DIR_ENV: &str = "LYRICBRIDGE_DATA_DIR";
/// Data directory variable of the original application.
pub const LEGACY_DATA_DIR_ENV: &str = "MUSICLYRICAPP_DATA_DIR";
pub const CONFIG_FILE_NAME: &str = "config.toml";
pub const LEGACY_CONFIG_FILE_NAME: &str = "MusicLyricAppSetting.json";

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
            format: r.format,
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
    /// Remembered output folder.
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
            folder: String::new(),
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

/// Data directory of the original application (`$MUSICLYRICAPP_DATA_DIR` or `<ApplicationData>/MusicLyricApp`).
pub fn legacy_data_dir() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(LEGACY_DATA_DIR_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    // .NET's ApplicationData is %APPDATA% on Windows and $XDG_CONFIG_HOME (or ~/.config) elsewhere.
    let base = if cfg!(windows) {
        directories::BaseDirs::new().map(|b| b.config_dir().to_path_buf())
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join(".config")))
    };
    base.map(|b| b.join("MusicLyricApp"))
}

/// Result of loading settings.
#[derive(Debug)]
pub struct LoadedSettings {
    pub settings: Settings,
    /// Path of the original application's settings, when they were imported on this load.
    pub imported_from: Option<PathBuf>,
}

/// Loads `config.toml`; on first start imports the original application's settings when they exist.
pub fn load_or_init(paths: &AppPaths) -> Result<LoadedSettings> {
    if paths.config_file.exists() {
        let text = std::fs::read_to_string(&paths.config_file)?;
        let mut settings: Settings = toml::from_str(&text)
            .map_err(|e| Error::Config(format!("{}: {e}", paths.config_file.display())))?;
        settings.sanitize();
        return Ok(LoadedSettings {
            settings,
            imported_from: None,
        });
    }

    if let Some(legacy) = legacy_data_dir().map(|d| d.join(LEGACY_CONFIG_FILE_NAME))
        && legacy.is_file()
    {
        match import_legacy_file(&legacy) {
            Ok(settings) => {
                save(paths, &settings)?;
                return Ok(LoadedSettings {
                    settings,
                    imported_from: Some(legacy),
                });
            }
            Err(e) => tracing::warn!("could not import {}: {e}", legacy.display()),
        }
    }

    Ok(LoadedSettings {
        settings: Settings::default(),
        imported_from: None,
    })
}

/// Writes `config.toml` atomically.
pub fn save(paths: &AppPaths, settings: &Settings) -> Result<()> {
    std::fs::create_dir_all(&paths.data_dir)?;
    let text = toml::to_string_pretty(settings).map_err(|e| Error::Config(e.to_string()))?;
    crate::storage::write_atomic(&paths.config_file, text.as_bytes())
}

/// Reads the original application's `MusicLyricAppSetting.json`.
pub fn import_legacy_file(path: &Path) -> Result<Settings> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    import_legacy_json(text.trim_start_matches('\u{feff}'))
}

/// Converts the original application's settings JSON (PascalCase keys, enums as integers).
pub fn import_legacy_json(text: &str) -> Result<Settings> {
    let root: Value = serde_json::from_str(text)?;
    let empty = Value::Object(Default::default());
    let config = root.get("Config").unwrap_or(&empty);
    let param = root.get("Param").unwrap_or(&empty);
    let trans = config.get("TransConfig").unwrap_or(&empty);

    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let b = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool);
    let i = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64);

    let mut out = Settings::default();
    macro_rules! set {
        ($target:expr, $val:expr) => {
            if let Some(v) = $val {
                $target = v;
            }
        };
    }
    macro_rules! set_enum {
        ($target:expr, $ty:ty, $v:expr, $k:expr) => {
            if let Some(v) = i($v, $k).and_then(<$ty>::from_legacy) {
                $target = v;
            }
        };
    }

    set!(out.general.language, s(config, "Language"));
    set_enum!(out.general.theme, ThemeMode, config, "ThemeMode");
    set!(
        out.general.aggregated_search,
        b(config, "AggregatedBlurSearch")
    );
    set!(
        out.general.auto_read_clipboard,
        b(config, "AutoReadClipboard")
    );
    set!(out.general.auto_check_update, b(config, "AutoCheckUpdate"));
    set!(
        out.general.confirm_before_exit,
        b(config, "ConfirmBeforeExit")
    );
    set!(
        out.general.enable_file_logging,
        b(config, "EnableFileLogging")
    );

    if let Some(p) = i(param, "SearchSource").and_then(ProviderId::from_legacy) {
        out.search.provider = p;
    }
    set_enum!(out.search.kind, SearchKind, param, "SearchType");

    let l = &mut out.lyrics;
    set!(l.lrc_timestamp_format, s(config, "LrcTimestampFormat"));
    set!(l.srt_timestamp_format, s(config, "SrtTimestampFormat"));
    set_enum!(l.verbatim, VerbatimMode, config, "VerbatimLyricMode");
    set!(l.ignore_empty, b(config, "IgnoreEmptyLyric"));
    set_enum!(l.dot, DotType, config, "DotType");
    set_enum!(l.chinese, ChineseConvert, config, "ChineseProcessRule");
    set!(l.separate_isolated, b(config, "SeparateFileForIsolated"));
    if let Some(types) = s(config, "OutputLyricTypes") {
        l.kinds = types
            .split(',')
            .filter_map(|t| t.trim().parse::<i64>().ok())
            .filter_map(LyricKind::from_legacy)
            .collect();
    }
    set_enum!(l.lost_rule, TransLostRule, trans, "LostRule");
    // 0 was the original default; keep LyricBridge's default (300 ms) unless a tolerance was chosen.
    if let Some(v) = i(trans, "MatchPrecisionDeviation").filter(|v| *v > 0) {
        l.match_tolerance_ms = v;
    }
    set_enum!(l.layout, LyricLayout, param, "ShowLrcType");
    set!(l.merge_separator, s(param, "LrcMergeSeparator"));
    set_enum!(l.format, OutputFormat, param, "OutputFileFormat");

    let o = &mut out.output;
    set_enum!(o.encoding, OutputEncoding, param, "Encoding");
    set!(o.file_name_template, s(config, "OutputFileNameFormat"));
    set!(o.singer_separator, s(config, "SingerSeparator"));
    if let Some(v) = i(config, "SingerCountLimit") {
        o.singer_limit = v.clamp(-1, i32::MAX as i64) as i32;
    }
    set_enum!(o.conflict, FileConflict, config, "FileConflictStrategy");
    set!(o.conflict_suffix, s(config, "FileConflictSuffixPattern"));
    set!(o.folder, s(config, "LastSaveFolderPath"));
    set!(
        o.download_cover_and_audio,
        b(config, "DownloadCoverAndSongLinkOnSave")
    );
    set!(o.skip_pure_music, b(config, "IgnorePureMusicInSave"));

    set!(out.cache.folder, s(config, "SearchCacheFolderPath"));
    if let Some(v) = i(config, "SearchCacheMaxSizeMb") {
        out.cache.max_size_mb = v.clamp(1, 2048) as u32;
    }
    if let Some(v) = i(config, "SearchCacheStartupLoadLimit") {
        out.cache.startup_load_limit = v.clamp(0, 5000) as u32;
    }

    set_enum!(
        out.network.proxy_mode,
        ProxyMode,
        config,
        "NetworkProxyMode"
    );
    set!(out.network.proxy_host, s(config, "ProxyHost"));
    if let Some(v) = i(config, "ProxyPort") {
        out.network.proxy_port = u16::try_from(v).unwrap_or(80);
    }
    set!(out.network.proxy_username, s(config, "ProxyUsername"));
    set!(out.network.proxy_password, s(config, "ProxyPassword"));

    set!(out.translate.baidu_app_id, s(trans, "BaiduTranslateAppId"));
    set!(out.translate.baidu_secret, s(trans, "BaiduTranslateSecret"));
    set!(out.translate.caiyun_token, s(trans, "CaiYunToken"));

    if let Some(c) = s(config, "NetEaseCookie") {
        out.set_credential(&ProviderId::NETEASE, CRED_COOKIE, c);
    }
    if let Some(c) = s(config, "QQMusicCookie") {
        out.set_credential(&ProviderId::QQ, CRED_COOKIE, c);
    }
    if let Some(d) = s(config, "SodaMusicDeviceId") {
        out.set_credential(&ProviderId::SODA, CRED_DEVICE_ID, d);
    }

    out.sanitize();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn imports_legacy_settings() {
        let json = r#"{"Config":{"Language":"en-US","LrcTimestampFormat":"[mm:ss.SS]","VerbatimLyricMode":2,
            "OutputLyricTypes":"1,0,5","NetEaseCookie":"MUSIC_U=abc","SodaMusicDeviceId":"7123",
            "TransConfig":{"LostRule":2,"MatchPrecisionDeviation":30,"CaiYunToken":"tok"},
            "FileConflictStrategy":1,"SearchCacheMaxSizeMb":99999},
            "Param":{"SearchSource":1,"SearchType":2,"ShowLrcType":2,"LrcMergeSeparator":" | ","OutputFileFormat":1,"Encoding":3}}"#;
        let s = import_legacy_json(json).unwrap();
        assert_eq!(s.general.language, "en-US");
        assert_eq!(s.lyrics.lrc_timestamp_format, "[mm:ss.SS]");
        assert_eq!(s.lyrics.verbatim, VerbatimMode::A2);
        assert_eq!(
            s.lyrics.kinds,
            vec![LyricKind::OriginTrans, LyricKind::Origin, LyricKind::Pinyin]
        );
        assert_eq!(s.lyrics.lost_rule, TransLostRule::FillOrigin);
        assert_eq!(s.lyrics.match_tolerance_ms, 30);
        let zero =
            import_legacy_json(r#"{"Config":{"TransConfig":{"MatchPrecisionDeviation":0}}}"#)
                .unwrap();
        assert_eq!(
            zero.lyrics.match_tolerance_ms, 300,
            "the original default 0 maps to the new default"
        );
        assert_eq!(s.lyrics.layout, LyricLayout::Merge);
        assert_eq!(s.lyrics.format, OutputFormat::Srt);
        assert_eq!(s.output.encoding, OutputEncoding::Utf16);
        assert_eq!(s.output.conflict, FileConflict::AppendNumber);
        assert_eq!(s.cache.max_size_mb, 2048);
        assert_eq!(s.search.provider, ProviderId::QQ);
        assert_eq!(s.search.kind, SearchKind::Playlist);
        assert_eq!(s.translate.caiyun_token, "tok");
        assert_eq!(
            s.credentials(&ProviderId::NETEASE)
                .get(CRED_COOKIE)
                .unwrap(),
            "MUSIC_U=abc"
        );
        assert_eq!(
            s.credentials(&ProviderId::SODA)
                .get(CRED_DEVICE_ID)
                .unwrap(),
            "7123"
        );
    }

    #[test]
    fn load_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::in_dir(dir.path());
        let mut s = Settings::default();
        s.general.theme = ThemeMode::Dark;
        save(&paths, &s).unwrap();
        let loaded = load_or_init(&paths).unwrap();
        assert_eq!(loaded.settings.general.theme, ThemeMode::Dark);
        assert!(loaded.imported_from.is_none());
    }
}
