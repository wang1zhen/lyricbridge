//! YouTube Music (planned).
//!
//! * **Catalog**: the InnerTube API (`https://music.youtube.com/youtubei/v1/search`, `/browse`, `/next`) with
//!   the WEB_REMIX client context; no account needed for public data, a cookie for personal playlists.
//! * **Lyrics**: `/next` returns a lyrics browse id; `/browse` with it returns plain text
//!   ([`LyricFormat::Plain`]) and, for some songs, timed lines that map to LRC.
//! * **Links**: `music.youtube.com/watch?v={videoId}`, `/playlist?list={id}`, `/browse/MPREb_…` for albums.
//!
//! [`LyricFormat::Plain`]: lyricbridge_core::model::LyricFormat::Plain

use lyricbridge_core::model::SearchKind;
use lyricbridge_core::provider::*;

pub struct YouTubeMusic {
    descriptor: ProviderDescriptor,
}

impl YouTubeMusic {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("youtube_music"),
                name_key: "Provider.YouTubeMusic",
                name: "YouTube Music",
                website: Some("https://music.youtube.com/"),
                song_page_template: "https://music.youtube.com/watch?v={id}",
                link: LinkSpec {
                    host: "music.youtube.com",
                    keywords: &[
                        (SearchKind::Song, "watch?v="),
                        (SearchKind::Album, "browse/"),
                        (SearchKind::Playlist, "list="),
                    ],
                    id_rule: IdRule::Token,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: false,
                    translation: false,
                    transliteration: false,
                    isrc: false,
                },
                auth: AuthKind::Cookie {
                    required_keys: &[&["SAPISID", "__Secure-3PAPISID"]],
                },
            },
        }
    }
}

impl Default for YouTubeMusic {
    fn default() -> Self {
        Self::new()
    }
}

super::skeleton_provider!(YouTubeMusic);
