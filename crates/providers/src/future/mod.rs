//! Skeletons of providers planned for later. Each one declares its descriptor and capabilities so the UI can
//! list it, and documents how the integration is meant to work. Every network method returns
//! [`Error::Unsupported`](lyricbridge_core::Error::Unsupported) until it is implemented.

mod apple_music;
mod spotify;
mod youtube_music;

pub use apple_music::AppleMusic;
pub use spotify::Spotify;
pub use youtube_music::YouTubeMusic;

use lyricbridge_core::provider::ProviderRegistry;

pub fn register(r: &mut ProviderRegistry) {
    r.register(Spotify::new());
    r.register(AppleMusic::new());
    r.register(YouTubeMusic::new());
}

/// Implements the required trait methods as "unsupported" for a skeleton provider.
macro_rules! skeleton_provider {
    ($ty:ty) => {
        #[async_trait::async_trait]
        impl lyricbridge_core::provider::MusicProvider for $ty {
            fn descriptor(&self) -> &lyricbridge_core::provider::ProviderDescriptor {
                &self.descriptor
            }

            async fn search(
                &self,
                _cx: &lyricbridge_core::provider::RequestCx,
                _keyword: &str,
                _kind: lyricbridge_core::model::SearchKind,
            ) -> lyricbridge_core::Result<lyricbridge_core::model::SearchResults> {
                Err(lyricbridge_core::Error::Unsupported("search"))
            }

            async fn songs(
                &self,
                _cx: &lyricbridge_core::provider::RequestCx,
                _ids: &[String],
            ) -> lyricbridge_core::Result<
                Vec<(
                    String,
                    lyricbridge_core::Result<lyricbridge_core::model::Song>,
                )>,
            > {
                Err(lyricbridge_core::Error::Unsupported("songs"))
            }

            async fn lyrics(
                &self,
                _cx: &lyricbridge_core::provider::RequestCx,
                _song: &lyricbridge_core::model::Song,
                _verbatim: bool,
            ) -> lyricbridge_core::Result<lyricbridge_core::model::RawLyrics> {
                Err(lyricbridge_core::Error::Unsupported("lyrics"))
            }
        }
    };
}
pub(crate) use skeleton_provider;
