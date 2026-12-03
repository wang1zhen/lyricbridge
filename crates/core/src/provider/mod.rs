//! The provider abstraction: what LyricBridge needs from a music service.
//!
//! A provider is any type implementing [`MusicProvider`]. NetEase, QQ Music and Soda Music live in the
//! `lyricbridge-providers` crate; YouTube Music, Apple Music, Spotify and others can be added the same way
//! (see `docs/adding-a-provider.md`). Nothing outside a provider hard-codes a service: the GUI and CLI read
//! [`ProviderDescriptor`] and [`Capabilities`] to decide what to show.

pub mod link;
mod registry;

pub use link::{InputTarget, Resolution, resolve_input_offline};
pub use registry::ProviderRegistry;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::error::{Error, Result};
use crate::model::{Album, Playlist, RawLyrics, SearchKind, SearchResults, Song, SongRef};

/// Stable identifier of a provider, such as `"netease"`. Used in config files, caches and on the command line.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct ProviderId(Cow<'static, str>);

impl ProviderId {
    pub const NETEASE: ProviderId = ProviderId(Cow::Borrowed("netease"));
    pub const QQ: ProviderId = ProviderId(Cow::Borrowed("qq"));
    pub const SODA: ProviderId = ProviderId(Cow::Borrowed("soda"));

    pub const fn from_static(id: &'static str) -> Self {
        ProviderId(Cow::Borrowed(id))
    }

    pub fn new(id: impl Into<String>) -> Self {
        ProviderId(Cow::Owned(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `SearchSourceEnum` value of the original application.
    pub fn from_legacy(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::NETEASE),
            1 => Some(Self::QQ),
            2 => Some(Self::SODA),
            _ => None,
        }
    }

    /// `SearchSourceEnum` name of the original application (used in old cache file names).
    pub fn from_legacy_name(name: &str) -> Option<Self> {
        match name {
            "NET_EASE_MUSIC" | "网易云" | "NetEase Music" => Some(Self::NETEASE),
            "QQ_MUSIC" | "QQ音乐" | "QQ Music" => Some(Self::QQ),
            "SODA_MUSIC" => Some(Self::SODA),
            _ => None,
        }
    }
}

impl fmt::Debug for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for ProviderId {
    fn from(s: &str) -> Self {
        match s {
            "netease" => Self::NETEASE,
            "qq" => Self::QQ,
            "soda" => Self::SODA,
            other => ProviderId::new(other),
        }
    }
}

/// How a provider signs users in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthKind {
    /// No account.
    None,
    /// A browser cookie pasted by the user. `required_keys` lists groups of cookie names; one name of every
    /// group must be present for the cookie to look signed in.
    Cookie {
        required_keys: &'static [&'static [&'static str]],
    },
    /// An anonymous device id the provider generates itself.
    DeviceId,
    /// OAuth access / refresh tokens (future providers such as Spotify).
    OAuth,
    /// A token the user copies from the service (future providers such as Apple Music).
    ApiToken,
}

/// What a provider can do. The GUI enables controls and the CLI validates arguments from this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Kinds supported by keyword search.
    pub search_kinds: &'static [SearchKind],
    /// Kinds that can be opened by id or link.
    pub lookup_kinds: &'static [SearchKind],
    pub song_link: bool,
    pub verbatim: bool,
    pub translation: bool,
    pub transliteration: bool,
    pub isrc: bool,
}

impl Capabilities {
    pub fn supports_search(&self, kind: SearchKind) -> bool {
        self.search_kinds.contains(&kind)
    }
    pub fn supports_lookup(&self, kind: SearchKind) -> bool {
        self.lookup_kinds.contains(&kind)
    }
}

/// Which ids a provider accepts without a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdRule {
    /// Digits only (NetEase, Soda).
    Numeric,
    /// ASCII letters and digits (QQ song mids).
    Alphanumeric,
    /// ASCII letters, digits, `-`, `_` and `.` (YouTube video ids, base62 ids).
    Token,
}

impl IdRule {
    pub fn accepts(self, s: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        match self {
            IdRule::Numeric => s.chars().all(|c| c.is_numeric()),
            IdRule::Alphanumeric => s.chars().all(|c| c.is_ascii_alphanumeric()),
            IdRule::Token => s.chars().all(Self::token_char),
        }
    }

    /// Characters of a [`IdRule::Token`] id (YouTube video ids use `-` and `_`).
    pub fn token_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
    }
}

/// How links of a provider look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpec {
    /// Text that marks a link as this provider's (e.g. `163.com`).
    pub host: &'static str,
    /// Text right before the id in a link, per kind (e.g. `song?id=`).
    pub keywords: &'static [(SearchKind, &'static str)],
    pub id_rule: IdRule,
}

impl LinkSpec {
    pub fn keyword(&self, kind: SearchKind) -> Option<&'static str> {
        self.keywords
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| *v)
    }
}

/// Static description of a provider.
#[derive(Debug, Clone)]
pub struct ProviderDescriptor {
    pub id: ProviderId,
    /// Localization key of the display name.
    pub name_key: &'static str,
    /// Fallback display name when the key is missing.
    pub name: &'static str,
    /// Website where users sign in and copy their cookie.
    pub website: Option<&'static str>,
    /// Song web page; `{id}` is replaced by the display id.
    pub song_page_template: &'static str,
    pub link: LinkSpec,
    pub capabilities: Capabilities,
    pub auth: AuthKind,
}

impl ProviderDescriptor {
    pub fn song_page_url(&self, display_id: &str) -> String {
        self.song_page_template
            .replace("{id}", &url_escape(display_id))
    }
}

fn url_escape(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// Per-provider credentials: cookie, tokens or device id, stored as free-form key / value pairs so a new
/// provider needs no new config fields.
pub type Credentials = BTreeMap<String, String>;

/// Credential key of a browser cookie.
pub const CRED_COOKIE: &str = "cookie";
/// Credential key of an anonymous device id.
pub const CRED_DEVICE_ID: &str = "device_id";

/// Everything a provider call needs from the host application.
#[derive(Clone)]
pub struct RequestCx {
    pub http: reqwest::Client,
    pub credentials: Arc<Credentials>,
}

impl RequestCx {
    pub fn new(http: reqwest::Client, credentials: Credentials) -> Self {
        Self {
            http,
            credentials: Arc::new(credentials),
        }
    }

    pub fn credential(&self, key: &str) -> Option<&str> {
        self.credentials
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
    }

    pub fn cookie(&self) -> Option<&str> {
        self.credential(CRED_COOKIE)
    }
}

/// Result of a sign-in check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LoginStatus {
    /// The provider has no account.
    NotApplicable,
    NotConfigured,
    /// The cookie lacks the keys a signed-in cookie has.
    Malformed,
    Valid {
        nickname: Option<String>,
    },
    Invalid,
    Unknown {
        reason: String,
    },
}

/// A music service. Only [`descriptor`](Self::descriptor), [`search`](Self::search),
/// [`songs`](Self::songs) and [`lyrics`](Self::lyrics) are required; the rest default to "unsupported".
#[async_trait]
pub trait MusicProvider: Send + Sync + 'static {
    fn descriptor(&self) -> &ProviderDescriptor;

    fn id(&self) -> &ProviderId {
        &self.descriptor().id
    }

    /// Rewrites share links that use another URL scheme into the canonical one (QQ `playsong.html?songid=`).
    fn rewrite_share_link(&self, input: &str) -> String {
        input.to_owned()
    }

    /// When `input` is a short link that must be followed to find the id, the URL to request.
    fn short_link(&self, _input: &str) -> Option<String> {
        None
    }

    /// Fills missing credentials the provider can create itself (an anonymous device id). Returns `true`
    /// when `creds` changed and should be saved.
    fn init_credentials(&self, _creds: &mut Credentials) -> bool {
        false
    }

    /// Keyword search.
    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults>;

    /// Song details for display ids. The result keeps the input order; ids that failed carry their error.
    async fn songs(
        &self,
        cx: &RequestCx,
        display_ids: &[String],
    ) -> Result<Vec<(String, Result<Song>)>>;

    async fn album(&self, _cx: &RequestCx, _id: &str) -> Result<Album> {
        Err(Error::Unsupported("album"))
    }

    async fn playlist(&self, _cx: &RequestCx, _id: &str) -> Result<Playlist> {
        Err(Error::Unsupported("playlist"))
    }

    /// Lyrics of a song. With `verbatim`, the provider returns word-timed lyrics where it has them.
    async fn lyrics(&self, cx: &RequestCx, song: &Song, verbatim: bool) -> Result<RawLyrics>;

    /// Direct audio link.
    async fn song_link(&self, _cx: &RequestCx, _song: &SongRef) -> Result<String> {
        Err(Error::Unsupported("song link"))
    }

    /// Checks whether the configured credentials are signed in.
    async fn check_login(&self, _cx: &RequestCx) -> Result<LoginStatus> {
        Ok(LoginStatus::NotApplicable)
    }
}

pub type DynProvider = Arc<dyn MusicProvider>;
