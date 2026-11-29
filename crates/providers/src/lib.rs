//! Music providers of LyricBridge.
//!
//! | id        | service             | search kinds          | lyric format |
//! |-----------|---------------------|-----------------------|--------------|
//! | `netease` | NetEase Cloud Music | song, album, playlist | LRC / YRC    |
//! | `qq`      | QQ Music            | song, album, playlist | QRC          |
//! | `soda`    | Soda Music (汽水音乐) | song                  | KRC          |
//!
//! With the `experimental-providers` feature, skeletons of Spotify, Apple Music and YouTube Music are
//! registered too; they describe the planned integration and return "unsupported" for now.

pub mod util;

#[cfg(feature = "experimental-providers")]
pub mod future;
#[cfg(feature = "netease")]
pub mod netease;
#[cfg(feature = "qq")]
pub mod qq;
#[cfg(feature = "soda")]
pub mod soda;

use lyricbridge_core::provider::ProviderRegistry;

/// A registry with every provider compiled in, in display order.
pub fn default_registry() -> ProviderRegistry {
    #[allow(unused_mut)]
    let mut r = ProviderRegistry::new();
    #[cfg(feature = "netease")]
    r.register(netease::NetEase::new());
    #[cfg(feature = "qq")]
    r.register(qq::QqMusic::new());
    #[cfg(feature = "soda")]
    r.register(soda::Soda::new());
    #[cfg(feature = "experimental-providers")]
    future::register(&mut r);
    r
}
