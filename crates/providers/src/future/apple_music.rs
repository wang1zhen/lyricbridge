//! Apple Music (planned).
//!
//! * **Catalog**: Apple Music API (`https://api.music.apple.com/v1/catalog/{storefront}/search`, `/songs/{id}`,
//!   `/albums/{id}`, `/playlists/{id}`) with a developer token; the user's `media-user-token` is needed for
//!   lyrics. Songs carry `attributes.isrc`.
//! * **Lyrics**: `/songs/{id}/syllable-lyrics` (or `/lyrics`) returns TTML; [`LyricFormat::Ttml`] is already
//!   converted by the lyric engine (lines and syllables).
//! * **Links**: `music.apple.com/{storefront}/album/{name}/{albumId}?i={songId}`, `/playlist/{name}/pl.{id}`.
//!
//! [`LyricFormat::Ttml`]: lyricbridge_core::model::LyricFormat::Ttml

use lyricbridge_core::model::SearchKind;
use lyricbridge_core::provider::*;

pub struct AppleMusic {
    descriptor: ProviderDescriptor,
}

impl AppleMusic {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("apple_music"),
                name_key: "Provider.AppleMusic",
                name: "Apple Music",
                website: Some("https://music.apple.com/"),
                song_page_template: "https://music.apple.com/song/{id}",
                link: LinkSpec {
                    host: "music.apple.com",
                    keywords: &[
                        (SearchKind::Song, "?i="),
                        (SearchKind::Album, "album/"),
                        (SearchKind::Playlist, "playlist/"),
                    ],
                    id_rule: IdRule::Token,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: true,
                    translation: false,
                    transliteration: false,
                    isrc: true,
                },
                auth: AuthKind::ApiToken,
            },
        }
    }
}

impl Default for AppleMusic {
    fn default() -> Self {
        Self::new()
    }
}

super::skeleton_provider!(AppleMusic);
