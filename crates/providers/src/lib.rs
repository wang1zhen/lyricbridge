//! Music providers of LyricBridge.
//!
//! | id        | service             | search kinds          | lyric format |
//! |-----------|---------------------|-----------------------|--------------|
//! | `netease` | NetEase Cloud Music | song, album, playlist | LRC / YRC    |
//! | `qq`      | QQ Music            | song, album, playlist | QRC          |
//! | `soda`    | Soda Music (汽水音乐) | song                  | KRC          |
//! | `kugou`   | Kugou Music (酷狗)     | song, album, playlist | KRC (+ translation, romanization) |
//! | `kuwo`    | Kuwo Music (酷我)      | song                  | LRC          |
//! | `migu`    | Migu Music (咪咕)      | song                  | LRC / MRC, TRC translation |
//! | `lrclib`  | LRCLIB                | song                  | LRC / plain  |
//! | `youtube_music` | YouTube Music   | song                  | plain (LRC when timed lines are offered) |
//!
//! With the `experimental-providers` feature, skeletons of Spotify and Apple Music are registered too; they
//! describe the planned integration and return "unsupported" for now.

mod memo;
pub mod util;

#[cfg(feature = "experimental-providers")]
pub mod future;
#[cfg(feature = "kugou")]
pub mod kugou;
#[cfg(feature = "kuwo")]
pub mod kuwo;
#[cfg(feature = "lrclib")]
pub mod lrclib;
#[cfg(feature = "migu")]
pub mod migu;
#[cfg(feature = "netease")]
pub mod netease;
#[cfg(feature = "qq")]
pub mod qq;
#[cfg(feature = "soda")]
pub mod soda;
#[cfg(feature = "youtube_music")]
pub mod youtube_music;

use lyricbridge_core::provider::ProviderRegistry;

/// A registry with every provider compiled in, in display order.
pub fn default_registry() -> ProviderRegistry {
    #[allow(unused_mut)]
    let mut r = ProviderRegistry::new();
    #[cfg(feature = "netease")]
    r.register(netease::NetEase::new());
    #[cfg(feature = "qq")]
    r.register(qq::QqMusic::new());
    #[cfg(feature = "kugou")]
    r.register(kugou::Kugou::new());
    #[cfg(feature = "kuwo")]
    r.register(kuwo::Kuwo::new());
    #[cfg(feature = "migu")]
    r.register(migu::Migu::new());
    #[cfg(feature = "soda")]
    r.register(soda::Soda::new());
    #[cfg(feature = "lrclib")]
    r.register(lrclib::Lrclib::new());
    #[cfg(feature = "youtube_music")]
    r.register(youtube_music::YouTubeMusic::new());
    #[cfg(feature = "experimental-providers")]
    future::register(&mut r);
    r
}
