//! Spotify (planned).
//!
//! * **Catalog**: Web API (`https://api.spotify.com/v1/search`, `/tracks`, `/albums/{id}/tracks`,
//!   `/playlists/{id}/tracks`) with an OAuth access token (PKCE flow, refresh token stored in the
//!   provider's credentials as `access_token` / `refresh_token`). Tracks carry `external_ids.isrc`.
//! * **Lyrics**: Spotify's lyrics are licensed from Musixmatch and only exposed to the web player
//!   (`spclient` color-lyrics endpoint with an `sp_dc` cookie). Each line has `startTimeMs` and `words`;
//!   convert to [`LyricFormat::Lrc`](lyricbridge_core::model::LyricFormat). A safer route is to match by ISRC
//!   on another provider (`Capabilities::isrc`).
//! * **Links**: `open.spotify.com/track/{base62}`, `/album/…`, `/playlist/…`; ids are base62 tokens.

use lyricbridge_core::model::SearchKind;
use lyricbridge_core::provider::*;

pub struct Spotify {
    descriptor: ProviderDescriptor,
}

impl Spotify {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("spotify"),
                name_key: "Provider.Spotify",
                name: "Spotify",
                website: Some("https://open.spotify.com/"),
                song_page_template: "https://open.spotify.com/track/{id}",
                link: LinkSpec {
                    host: "open.spotify.com",
                    keywords: &[
                        (SearchKind::Song, "track/"),
                        (SearchKind::Album, "album/"),
                        (SearchKind::Playlist, "playlist/"),
                    ],
                    id_rule: IdRule::Alphanumeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: false,
                    translation: false,
                    transliteration: false,
                    isrc: true,
                },
                auth: AuthKind::OAuth,
            },
        }
    }
}

impl Default for Spotify {
    fn default() -> Self {
        Self::new()
    }
}

super::skeleton_provider!(Spotify);
