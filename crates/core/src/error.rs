//! Error type shared by every LyricBridge crate.
//!
//! Each variant maps to a localization key (`Error.*`, reused from the original application) so the GUI
//! and CLI can show a translated message with [`Error::i18n_key`] and [`Error::i18n_args`].

use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the input is empty")]
    InputEmpty,
    #[error("the input is not a valid id or link: {0}")]
    InputIdIllegal(String),
    #[error("the share link could not be opened: {0}")]
    ShortLinkUnreachable(String),
    #[error("the playlist does not exist or could not be fetched")]
    PlaylistNotExist,
    #[error("the album does not exist or could not be fetched")]
    AlbumNotExist,
    #[error("the song does not exist or could not be fetched")]
    SongNotExist,
    #[error("no lyrics are available for this song")]
    LyricNotExist,
    #[error("this song is instrumental; saving was skipped")]
    PureMusicSkipped,
    #[error("the request needs a signed-in cookie, or the cookie expired")]
    NeedLogin,
    #[error("the request was rate limited")]
    RateLimited,
    #[error("this source only supports song search")]
    SearchSongOnly,
    #[error("the operation is not supported: {0}")]
    Unsupported(&'static str),
    #[error("network error: {0}")]
    Network(String),
    #[error("the service returned an unexpected response: {0}")]
    Api(String),
    #[error("invalid SRT timestamp: {0}")]
    InvalidSrtTimestamp(String),
    #[error("no translation API is configured")]
    NoTranslateApi,
    #[error("the translation API rejected the credentials: {0}")]
    TranslateAuth(String),
    #[error("the translation API does not support this language pair")]
    TranslateLanguageNotSupported,
    #[error("the output folder is not available: {0}")]
    StorageFolder(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("the search returned no results")]
    SearchResultEmpty,
    #[error("the operation was cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Localization key of the message, from `assets/locales/*.json`.
    pub fn i18n_key(&self) -> &'static str {
        match self {
            Error::InputEmpty => "Error.INPUT_CONENT_EMPLT",
            Error::InputIdIllegal(_) => "Error.INPUT_ID_ILLEGAL",
            Error::ShortLinkUnreachable(_) => "Error.SHORT_LINK_UNREACHABLE",
            Error::PlaylistNotExist => "Error.PLAYLIST_NOT_EXIST",
            Error::AlbumNotExist => "Error.ALBUM_NOT_EXIST",
            Error::SongNotExist => "Error.SONG_NOT_EXIST",
            Error::LyricNotExist => "Error.LRC_NOT_EXIST",
            Error::PureMusicSkipped => "Error.PURE_MUSIC_IGNORE_SAVE",
            Error::NeedLogin => "Error.NEED_LOGIN",
            Error::RateLimited => "Error.API_RATE_LIMIT",
            Error::SearchSongOnly => "Error.SODA_SEARCH_SONG_ONLY",
            Error::Unsupported(_) => "Error.FUNCTION_NOT_SUPPORT",
            Error::Network(_) => "Error.NETWORK_ERROR",
            Error::InvalidSrtTimestamp(_) => "Error.InvalidSrtTimestamp",
            Error::NoTranslateApi => "Error.NOT_EXIST_TRANSLATE_API",
            Error::TranslateAuth(_) => "Error.BAIDU_TRANSLATE_AUTH_FAILED",
            Error::TranslateLanguageNotSupported => "Error.TRANSLATE_LANGUAGE_NOT_SUPPORT",
            Error::StorageFolder(_) => "Error.STORAGE_FOLDER_ERROR",
            Error::SearchResultEmpty => "Error.SEARCH_RESULT_EMPTY",
            Error::Api(_)
            | Error::Config(_)
            | Error::Cancelled
            | Error::Io(_)
            | Error::Json(_)
            | Error::Other(_) => "Error.SYSTEM_ERROR",
        }
    }

    /// Positional arguments for the localized message (`{0}`).
    pub fn i18n_args(&self) -> Vec<String> {
        match self {
            Error::InvalidSrtTimestamp(s) => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    /// Whether retrying later may help (network trouble or rate limiting).
    pub fn is_transient(&self) -> bool {
        matches!(self, Error::Network(_) | Error::RateLimited)
    }

    pub fn api(msg: impl fmt::Display) -> Self {
        Error::Api(msg.to_string())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.status().is_some_and(|s| s.as_u16() == 429) {
            return Error::RateLimited;
        }
        Error::Network(e.to_string())
    }
}
