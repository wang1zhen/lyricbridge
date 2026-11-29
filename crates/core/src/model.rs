//! Domain model: option enums and the song / album / playlist / lyric data that providers return.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::provider::ProviderId;

/// Declares an option enum together with:
/// * its serde / CLI name (`snake_case`),
/// * its integer value in the original C# application (for importing old settings and caches),
/// * its localization key (`Enum.<CSharpEnum>.<NAME>`).
macro_rules! option_enum {
    (
        $(#[$meta:meta])*
        $name:ident : $legacy_name:literal {
            $( $(#[$vmeta:meta])* $variant:ident = $legacy:literal, $cli:literal, $key:literal ),+ $(,)?
        }
        default = $default:ident
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $cli)] $variant ),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// Name used in config files and on the command line.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $cli),+ }
            }

            /// Localization key of the display label.
            pub fn i18n_key(self) -> &'static str {
                match self { $($name::$variant => concat!("Enum.", $legacy_name, ".", $key)),+ }
            }

            /// Value used by the original C# application.
            pub fn legacy_value(self) -> i64 {
                match self { $($name::$variant => $legacy),+ }
            }

            /// Converts a value of the original C# application.
            pub fn from_legacy(v: i64) -> Option<Self> {
                match v { $($legacy => Some($name::$variant),)+ _ => None }
            }

            pub fn variant_names() -> &'static [&'static str] {
                &[$($cli),+]
            }
        }

        impl Default for $name {
            fn default() -> Self { $name::$default }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }

        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let lower = s.trim().to_ascii_lowercase().replace('-', "_");
                match lower.as_str() {
                    $($cli => Ok($name::$variant),)+
                    _ => Err(format!(
                        "unknown value `{s}`, expected one of: {}",
                        [$($cli),+].join(", ")
                    )),
                }
            }
        }
    };
}

option_enum! {
    /// How several lyric types are laid out in one output (原 ShowLrcTypeEnum).
    LyricLayout: "ShowLrcTypeEnum" {
        /// Lines of every type interleaved by timestamp.
        Stagger = 0, "stagger", "STAGGER",
        /// Each type as its own block (or file).
        Isolated = 1, "isolated", "ISOLATED",
        /// Lines with the same timestamp merged into one line.
        Merge = 2, "merge", "MERGE",
    }
    default = Stagger
}

option_enum! {
    SearchKind: "SearchTypeEnum" {
        Song = 0, "song", "SONG_ID",
        Album = 1, "album", "ALBUM_ID",
        Playlist = 2, "playlist", "PLAYLIST_ID",
    }
    default = Song
}

option_enum! {
    /// Word-by-word ("verbatim") lyric output.
    VerbatimMode: "VerbatimLyricModeEnum" {
        Off = 0, "off", "DISABLE",
        /// `[00:01.000]你[00:01.500]好[00:02.000]`
        Standard = 1, "standard", "STANDARD_MODE",
        /// Enhanced LRC (A2): `[00:01.000]<00:01.000>你<00:01.500>好<00:02.000>`
        A2 = 2, "a2", "A2_MODE",
    }
    default = Off
}

option_enum! {
    /// Millisecond rounding when the timestamp format keeps fewer than 3 digits.
    DotType: "DotTypeEnum" {
        Down = 0, "down", "DOWN",
        HalfUp = 1, "half_up", "HALF_UP",
    }
    default = Down
}

option_enum! {
    OutputEncoding: "OutputEncodingEnum" {
        Utf8 = 0, "utf8", "UTF_8",
        Utf8Bom = 1, "utf8_bom", "UTF_8_BOM",
        Utf32 = 2, "utf32", "UTF_32",
        /// UTF-16 little endian with BOM (".NET Encoding.Unicode").
        Utf16 = 3, "utf16", "UNICODE",
    }
    default = Utf8
}

option_enum! {
    OutputFormat: "OutputFormatEnum" {
        Lrc = 0, "lrc", "LRC",
        Srt = 1, "srt", "SRT",
    }
    default = Lrc
}

option_enum! {
    /// What to output for an original line that has no translation.
    TransLostRule: "TransLyricLostRuleEnum" {
        Ignore = 0, "ignore", "IGNORE",
        EmptyLine = 1, "empty_line", "EMPTY_LINE",
        FillOrigin = 2, "fill_origin", "FILL_ORIGIN",
    }
    default = Ignore
}

option_enum! {
    ChineseConvert: "ChineseProcessRuleEnum" {
        Keep = 0, "keep", "IGNORE",
        Simplified = 1, "simplified", "SIMPLIFIED_CHINESE",
        Traditional = 2, "traditional", "TRADITIONAL_CHINESE",
    }
    default = Keep
}

option_enum! {
    /// One kind of lyric text in the output.
    LyricKind: "LyricsTypeEnum" {
        Origin = 0, "origin", "ORIGIN",
        /// The translation supplied by the source.
        OriginTrans = 1, "trans", "ORIGIN_TRANS",
        /// Chinese translation (machine translated when the source has none).
        Chinese = 2, "zh", "CHINESE",
        /// English translation (machine translated when the source has none).
        English = 3, "en", "ENGLISH",
        Transliteration = 4, "translit", "TRANSLITERATION",
        Pinyin = 5, "pinyin", "PINYIN",
    }
    default = Origin
}

option_enum! {
    ThemeMode: "ThemeModeEnum" {
        System = 0, "system", "FOLLOW_SYSTEM",
        Light = 1, "light", "LIGHT",
        Dark = 2, "dark", "DARK",
    }
    default = System
}

option_enum! {
    FileConflict: "FileConflictStrategyEnum" {
        Overwrite = 0, "overwrite", "OVERWRITE",
        AppendNumber = 1, "append_number", "APPEND_NUMBER",
    }
    default = Overwrite
}

option_enum! {
    ProxyMode: "NetworkProxyModeEnum" {
        System = 0, "system", "SYSTEM_PROXY",
        Direct = 1, "direct", "DIRECT_CONNECT",
        Http = 2, "http", "HTTP_PROXY",
    }
    default = System
}

option_enum! {
    /// Line ending used when writing lyric files.
    LineEnding: "LineEnding" {
        /// CRLF on Windows, LF elsewhere (what the original application did).
        Native = 0, "native", "NATIVE",
        Lf = 1, "lf", "LF",
        Crlf = 2, "crlf", "CRLF",
    }
    default = Native
}

impl LineEnding {
    pub fn sequence(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::Crlf => "\r\n",
            LineEnding::Native => {
                if cfg!(windows) {
                    "\r\n"
                } else {
                    "\n"
                }
            }
        }
    }

    /// Converts text that uses `\n` to this line ending.
    pub fn apply(self, text: &str) -> String {
        let seq = self.sequence();
        if seq == "\n" {
            text.to_owned()
        } else {
            text.replace('\n', seq)
        }
    }
}

/// Language of a lyric text, as detected by [`crate::lyric::lang`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    Other,
    English,
    Japanese,
    Korean,
    Russian,
    French,
    Italian,
    Chinese,
}

/// Format of a lyric text as delivered by a provider. [`crate::lyric::normalize`] turns every format into
/// plain LRC, so providers stay thin and new formats only need a converter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricFormat {
    /// Line-timed LRC, possibly with inline word timestamps.
    Lrc,
    /// NetEase YRC: `[start,dur](t,d,0)word…`, absolute word times.
    NeteaseYrc,
    /// QQ Music QRC (decrypted): `[start,dur]word(t,d)…`, timing after each word.
    Qrc,
    /// Soda Music KRC: `[start,dur]<offset,dur,0>word…`, offsets relative to the line.
    Krc,
    /// TTML (Apple Music style) with `<p begin end>` and optional `<span>` syllables.
    Ttml,
    /// Untimed text, one line per row.
    Plain,
}

/// A lyric text with its format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricText {
    pub format: LyricFormat,
    pub text: String,
}

impl LyricText {
    pub fn new(format: LyricFormat, text: impl Into<String>) -> Self {
        Self {
            format,
            text: text.into(),
        }
    }
    pub fn lrc(text: impl Into<String>) -> Self {
        Self::new(LyricFormat::Lrc, text)
    }
}

/// Lyrics as fetched from a provider, before normalization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawLyrics {
    pub original: Option<LyricText>,
    pub translation: Option<LyricText>,
    pub transliteration: Option<LyricText>,
}

/// Normalized lyrics (every text is LRC), ready for [`crate::lyric::render`]. Equivalent of `LyricVo`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub provider: ProviderId,
    #[serde(default)]
    pub original: String,
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub transliteration: String,
    /// Song duration in milliseconds (used as the end of the last SRT cue).
    #[serde(default)]
    pub duration_ms: i64,
}

impl Lyrics {
    pub fn is_empty(&self) -> bool {
        self.original.is_empty() && self.translation.is_empty() && self.transliteration.is_empty()
    }

    pub fn has_translation(&self) -> bool {
        !self.translation.trim().is_empty()
    }

    /// Instrumental track detection: the original lyric is a provider-specific placeholder and there is no
    /// translation.
    pub fn is_pure_music(&self) -> bool {
        if self.original.is_empty() || !self.translation.is_empty() {
            return false;
        }
        crate::lyric::quirks_for(&self.provider)
            .pure_music_markers
            .iter()
            .any(|m| self.original.contains(m))
    }
}

/// Reference to a song on a provider: the internal id used by APIs and the id shown to users / used in links.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SongRef {
    pub provider: ProviderId,
    /// Id the provider's lyric / detail APIs use (QQ: numeric song id).
    pub id: String,
    /// Id shown to users and used in links (QQ: song mid). Same as `id` for most providers.
    pub display_id: String,
}

/// Song metadata (原 SongVo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub provider: ProviderId,
    pub id: String,
    pub display_id: String,
    pub name: String,
    #[serde(default)]
    pub artists: Vec<String>,
    #[serde(default)]
    pub album: String,
    /// Cover image URL.
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub duration_ms: i64,
    /// `yyyy-MM-dd` when known.
    #[serde(default)]
    pub publish_date: String,
    /// International Standard Recording Code, for matching across providers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
}

impl Song {
    pub fn song_ref(&self) -> SongRef {
        SongRef {
            provider: self.provider.clone(),
            id: self.id.clone(),
            display_id: self.display_id.clone(),
        }
    }

    pub fn artists_joined(&self, sep: &str) -> String {
        self.artists.join(sep)
    }
}

/// Minimal song entry of an album or playlist (原 SimpleSongVo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongSummary {
    pub id: String,
    pub display_id: String,
    pub name: String,
    #[serde(default)]
    pub artists: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub publish_date: String,
    pub songs: Vec<SongSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub songs: Vec<SongSummary>,
}

/// One row of a keyword search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SearchItem {
    Song {
        display_id: String,
        title: String,
        artists: Vec<String>,
        album: String,
        duration_ms: i64,
    },
    Album {
        display_id: String,
        name: String,
        artists: Vec<String>,
        song_count: i64,
        publish_date: String,
    },
    Playlist {
        display_id: String,
        name: String,
        author: String,
        description: String,
        play_count: i64,
        song_count: i64,
    },
}

impl SearchItem {
    pub fn display_id(&self) -> &str {
        match self {
            SearchItem::Song { display_id, .. }
            | SearchItem::Album { display_id, .. }
            | SearchItem::Playlist { display_id, .. } => display_id,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            SearchItem::Song { title, .. } => title,
            SearchItem::Album { name, .. } | SearchItem::Playlist { name, .. } => name,
        }
    }

    pub fn kind(&self) -> SearchKind {
        match self {
            SearchItem::Song { .. } => SearchKind::Song,
            SearchItem::Album { .. } => SearchKind::Album,
            SearchItem::Playlist { .. } => SearchKind::Playlist,
        }
    }
}

/// Keyword search results of one provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub provider: ProviderId,
    pub kind: SearchKind,
    pub items: Vec<SearchItem>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_round_trips() {
        assert_eq!("half-up".parse::<DotType>().unwrap(), DotType::HalfUp);
        assert_eq!(LyricKind::from_legacy(5), Some(LyricKind::Pinyin));
        assert_eq!(LyricLayout::Merge.i18n_key(), "Enum.ShowLrcTypeEnum.MERGE");
        assert_eq!(
            ChineseConvert::Keep.i18n_key(),
            "Enum.ChineseProcessRuleEnum.IGNORE"
        );
        assert!("bogus".parse::<OutputFormat>().is_err());
    }
}
