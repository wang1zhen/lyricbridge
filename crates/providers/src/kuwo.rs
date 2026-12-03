//! Kuwo Music (酷我音乐).
//!
//! * Search: `search.kuwo.cn/r.s` (the `mobi=1` variant answers strict JSON).
//! * Albums: `search.kuwo.cn/r.s?stype=albuminfo`; playlists: `nplserver.kuwo.cn/pl.svc?op=getlistinfo`.
//! * Lyrics: `www.kuwo.cn/openapi/v1/www/lyric/getlyric` returns line-timed `lrclist`.
//!
//! Kuwo has no public song-details endpoint any more, so details come from search and list results
//! (remembered in memory); a song opened by bare id falls back to the "title - artist" first lyric line.

use async_trait::async_trait;
use lyricbridge_core::lyric::Timestamp;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::Value;

use crate::memo::Memo;
use crate::util::{Json, parse_json, text};

const SEARCH: &str = "http://search.kuwo.cn/r.s";

pub struct Kuwo {
    descriptor: ProviderDescriptor,
    songs: Memo,
}

impl Default for Kuwo {
    fn default() -> Self {
        Self::new()
    }
}

/// Kuwo names carry HTML entities such as `&nbsp;`.
fn clean(s: &str) -> String {
    html_escape::decode_html_entities(s)
        .replace('\u{a0}', " ")
        .trim()
        .to_owned()
}

fn split_artists(s: &str) -> Vec<String> {
    clean(s)
        .split(['&', '、', ';'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect()
}

fn cover(short: &str) -> String {
    if short.is_empty() {
        return String::new();
    }
    let path = short.split_once('/').map_or(short, |(size, rest)| {
        if size.chars().all(|c| c.is_ascii_digit()) {
            rest
        } else {
            short
        }
    });
    format!("https://img2.kuwo.cn/star/albumcover/500/{path}")
}

/// `lrclist` → LRC.
pub fn lrclist_to_lrc(list: &[Value]) -> String {
    list.iter()
        .map(|l| {
            let secs: f64 = l.s("time").parse().unwrap_or(0.0);
            format!(
                "{}{}",
                Timestamp((secs * 1000.0).round() as i64).format_default(),
                l.s("lineLyric")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Kuwo {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("kuwo"),
                name_key: "Provider.Kuwo",
                name: "Kuwo Music",
                website: Some("https://www.kuwo.cn/"),
                song_page_template: "https://www.kuwo.cn/play_detail/{id}",
                link: LinkSpec {
                    host: "kuwo.cn",
                    keywords: &[
                        (SearchKind::Song, "play_detail/"),
                        (SearchKind::Album, "album_detail/"),
                        (SearchKind::Playlist, "playlist_detail/"),
                    ],
                    id_rule: IdRule::Numeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: false,
                    translation: false,
                    transliteration: false,
                    isrc: false,
                },
                auth: AuthKind::None,
            },
            songs: Memo::default(),
        }
    }

    async fn get(&self, cx: &RequestCx, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        let resp = cx
            .http
            .get(url)
            .header("Referer", "https://www.kuwo.cn/")
            .query(query)
            .send()
            .await?;
        parse_json(&text(resp).await?)
    }

    fn remember(
        &self,
        id: &str,
        name: &str,
        artist: &str,
        album: &str,
        duration_s: i64,
        cover_url: String,
    ) -> SongSummary {
        let song = Song {
            provider: self.descriptor.id.clone(),
            id: id.to_owned(),
            display_id: id.to_owned(),
            name: clean(name),
            artists: split_artists(artist),
            album: clean(album),
            cover_url,
            duration_ms: duration_s * 1000,
            publish_date: String::new(),
            isrc: None,
        };
        let summary = SongSummary {
            id: id.to_owned(),
            display_id: id.to_owned(),
            name: song.name.clone(),
            artists: song.artists.clone(),
        };
        self.songs.put(id, song);
        summary
    }

    async fn lrclist(&self, cx: &RequestCx, id: &str) -> Result<Vec<Value>> {
        let v = self
            .get(
                cx,
                "https://www.kuwo.cn/openapi/v1/www/lyric/getlyric",
                &[("musicId", id)],
            )
            .await?;
        Ok(v.o("data").arr("lrclist").to_vec())
    }
}

#[async_trait]
impl MusicProvider for Kuwo {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        if kind != SearchKind::Song {
            return Err(Error::SearchSongOnly);
        }
        let v = self
            .get(
                cx,
                SEARCH,
                &[
                    ("client", "kt"),
                    ("all", keyword),
                    ("pn", "0"),
                    ("rn", "20"),
                    ("vipver", "1"),
                    ("show_copyright_off", "1"),
                    ("newver", "1"),
                    ("ft", "music"),
                    ("cluster", "0"),
                    ("strategy", "2012"),
                    ("encoding", "utf8"),
                    ("rformat", "json"),
                    ("vermerge", "1"),
                    ("mobi", "1"),
                    ("issubtitle", "1"),
                ],
            )
            .await?;
        let items = v
            .arr("abslist")
            .iter()
            .filter_map(|x| {
                let id = x
                    .s("MUSICRID")
                    .rsplit('_')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                if id.is_empty() {
                    return None;
                }
                let s = self.remember(
                    &id,
                    &x.s("SONGNAME"),
                    &x.s("ARTIST"),
                    &x.s("ALBUM"),
                    x.i("DURATION"),
                    cover(&x.s("web_albumpic_short")),
                );
                Some(SearchItem::Song {
                    display_id: id,
                    title: s.name,
                    artists: s.artists,
                    album: clean(&x.s("ALBUM")),
                    duration_ms: x.i("DURATION") * 1000,
                })
            })
            .collect();
        Ok(SearchResults {
            provider: self.descriptor.id.clone(),
            kind,
            items,
        })
    }

    async fn songs(&self, cx: &RequestCx, ids: &[String]) -> Result<Vec<(String, Result<Song>)>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let r = match self.songs.get(id) {
                Some(s) => Ok(s),
                None => {
                    // No details endpoint: take "title - artist" from the first lyric line when it has one.
                    let list = self.lrclist(cx, id).await?;
                    if list.is_empty() {
                        Err(Error::SongNotExist)
                    } else {
                        let first = clean(&list[0].s("lineLyric"));
                        let (name, artists) = match first.split_once(" - ") {
                            Some((title, artist)) => {
                                (title.trim().to_owned(), split_artists(artist))
                            }
                            None => (format!("Kuwo {id}"), Vec::new()),
                        };
                        Ok(Song {
                            provider: self.descriptor.id.clone(),
                            id: id.clone(),
                            display_id: id.clone(),
                            name,
                            artists,
                            album: String::new(),
                            cover_url: String::new(),
                            duration_ms: 0,
                            publish_date: String::new(),
                            isrc: None,
                        })
                    }
                }
            };
            out.push((id.clone(), r));
        }
        Ok(out)
    }

    async fn album(&self, cx: &RequestCx, id: &str) -> Result<Album> {
        let v = self
            .get(
                cx,
                SEARCH,
                &[
                    ("pn", "0"),
                    ("rn", "500"),
                    ("stype", "albuminfo"),
                    ("albumid", id),
                    ("show_copyright_off", "1"),
                    ("alflac", "1"),
                    ("vipver", "1"),
                    ("sortby", "1"),
                    ("newver", "1"),
                    ("mobi", "1"),
                    ("encoding", "utf8"),
                    ("rformat", "json"),
                ],
            )
            .await?;
        let songs: Vec<SongSummary> = v
            .arr("musiclist")
            .iter()
            .map(|s| {
                self.remember(
                    &s.s("id"),
                    &s.s("name"),
                    &s.s("artist"),
                    &s.s("album"),
                    s.i("duration"),
                    String::new(),
                )
            })
            .collect();
        if songs.is_empty() {
            return Err(Error::AlbumNotExist);
        }
        Ok(Album {
            id: id.to_owned(),
            name: clean(&v.s("name")),
            company: clean(&v.s("company")),
            description: clean(&v.s("info")),
            publish_date: v.s("pub"),
            songs,
        })
    }

    async fn playlist(&self, cx: &RequestCx, id: &str) -> Result<Playlist> {
        let v = self
            .get(
                cx,
                "http://nplserver.kuwo.cn/pl.svc",
                &[
                    ("op", "getlistinfo"),
                    ("pid", id),
                    ("pn", "0"),
                    ("rn", "500"),
                    ("encode", "utf8"),
                    ("keyset", "pl2012"),
                    ("identity", "kuwo"),
                    ("pcmp4", "1"),
                    ("vipver", "MUSIC_9.0.5.0_W1"),
                    ("newver", "1"),
                ],
            )
            .await?;
        let songs: Vec<SongSummary> = v
            .arr("musiclist")
            .iter()
            .map(|s| {
                self.remember(
                    &s.s("id"),
                    &s.s("name"),
                    &s.s("artist"),
                    &s.s("album"),
                    s.i("duration"),
                    String::new(),
                )
            })
            .collect();
        if songs.is_empty() {
            return Err(Error::PlaylistNotExist);
        }
        Ok(Playlist {
            id: id.to_owned(),
            name: clean(&v.s("title")),
            author: clean(&v.s("uname")),
            description: clean(&v.s("info")),
            songs,
        })
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, _verbatim: bool) -> Result<RawLyrics> {
        let list = self.lrclist(cx, &song.display_id).await?;
        let lrc = lrclist_to_lrc(&list);
        Ok(RawLyrics {
            original: (!lrc.is_empty()).then(|| LyricText::lrc(lrc)),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(clean("晴天&nbsp;(KTV版)"), "晴天 (KTV版)");
        assert_eq!(
            cover("120/s4s71/94/1511898563.jpg"),
            "https://img2.kuwo.cn/star/albumcover/500/s4s71/94/1511898563.jpg"
        );
        let list: Vec<Value> = serde_json::from_str(
            r#"[{"lineLyric":"一九九五年","time":"16.12"},{"lineLyric":"x","time":"61.5"}]"#,
        )
        .unwrap();
        assert_eq!(lrclist_to_lrc(&list), "[00:16.120]一九九五年\n[01:01.500]x");
    }
}
