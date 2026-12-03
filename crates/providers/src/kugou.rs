//! Kugou Music (酷狗音乐).
//!
//! * Search, albums and playlists: the mobile CDN API (`mobilecdn.kugou.com/api/v3`).
//! * Song details: `m.kugou.com/app/i/getSongInfo.php`.
//! * Lyrics: `lyrics.kugou.com/search` then `/download?fmt=krc`. KRC is base64 of `krc1` + XOR(zlib(text)) with
//!   a fixed 16-byte key. The text uses the same `[start,dur]<offset,dur,0>word` layout as Soda Music and
//!   carries a `[language:…]` tag with the translation and the romanization.
//!
//! Songs are identified by their file hash (32 hex characters).

use std::io::Read;

use async_trait::async_trait;
use base64::Engine as _;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::Value;

use crate::memo::Memo;
use crate::util::{Json, parse_json, text};

const KRC_KEY: [u8; 16] = [
    64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
];
const MOBILE: &str = "http://mobilecdn.kugou.com/api/v3";

pub struct Kugou {
    descriptor: ProviderDescriptor,
    songs: Memo,
}

impl Default for Kugou {
    fn default() -> Self {
        Self::new()
    }
}

/// Decrypts a base64 KRC payload into its text.
pub fn decrypt_krc(content_b64: &str) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(content_b64.trim())
        .ok()?;
    let body = raw.strip_prefix(b"krc1")?;
    let xored: Vec<u8> = body
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KRC_KEY[i % KRC_KEY.len()])
        .collect();
    let mut out = String::new();
    flate2::read::ZlibDecoder::new(&xored[..])
        .read_to_string(&mut out)
        .ok()?;
    Some(out)
}

/// The original lyric, the translation and the romanization of a KRC text, as (KRC, LRC, LRC).
///
/// Header tags (`[ti:]`, `[ar:]`, `[hash:]`, `[language:]`…) are removed from the original. The translation
/// and romanization lines of the `language` tag are matched to the timed lines in order.
pub fn split_krc(krc: &str) -> (String, String, String) {
    let mut original = Vec::new();
    let mut starts = Vec::new();
    let mut language = None;
    for line in krc.lines() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if let Some(rest) = t.strip_prefix("[language:") {
            language = Some(rest.trim_end_matches(']').to_owned());
            continue;
        }
        let is_timed = t.starts_with('[')
            && t[1..].chars().next().is_some_and(|c| c.is_ascii_digit())
            && t.contains(',');
        if is_timed {
            let start: i64 = t[1..]
                .split(',')
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            starts.push(start);
            original.push(t.to_owned());
        } else if !(t.starts_with('[') && t.ends_with(']')) && !t.is_empty() {
            original.push(t.to_owned());
        }
    }

    let (mut trans, mut roma) = (String::new(), String::new());
    if let Some(lang) =
        language.and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
        && let Ok(v) = serde_json::from_slice::<Value>(&lang)
    {
        for part in v.arr("content") {
            let lines: Vec<String> = part
                .arr("lyricContent")
                .iter()
                .map(|l| {
                    l.as_array()
                        .map(|w| {
                            w.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default()
                })
                .collect();
            let target = match part.i("type") {
                1 => &mut trans,
                0 => &mut roma,
                _ => continue,
            };
            for (start, line) in starts.iter().zip(lines) {
                let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
                target.push_str(&format!(
                    "{}{}\n",
                    lyricbridge_core::lyric::Timestamp(*start).format_default(),
                    line
                ));
            }
        }
    }
    (original.join("\n"), trans, roma)
}

fn split_artists(s: &str) -> Vec<String> {
    s.split(['、', '&', '/'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `歌手 - 歌名` file names of list endpoints.
fn split_filename(filename: &str) -> (String, Vec<String>) {
    match filename.split_once(" - ") {
        Some((singer, name)) => (name.trim().to_owned(), split_artists(singer)),
        None => (filename.trim().to_owned(), Vec::new()),
    }
}

impl Kugou {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("kugou"),
                name_key: "Provider.Kugou",
                name: "Kugou Music",
                website: Some("https://www.kugou.com/"),
                song_page_template: "https://www.kugou.com/song/#hash={id}",
                link: LinkSpec {
                    host: "kugou.com",
                    keywords: &[
                        (SearchKind::Song, "hash="),
                        (SearchKind::Album, "albumid="),
                        (SearchKind::Playlist, "specialid="),
                    ],
                    id_rule: IdRule::Alphanumeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
                    song_link: false,
                    verbatim: true,
                    translation: true,
                    transliteration: true,
                    isrc: false,
                },
                auth: AuthKind::None,
            },
            songs: Memo::default(),
        }
    }

    async fn get(&self, cx: &RequestCx, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        parse_json(&text(cx.http.get(url).query(query).send().await?).await?)
    }

    fn remember(
        &self,
        hash: &str,
        name: String,
        artists: Vec<String>,
        album: String,
        duration_ms: i64,
    ) -> SongSummary {
        let hash = hash.to_uppercase();
        let song = Song {
            provider: self.descriptor.id.clone(),
            id: hash.clone(),
            display_id: hash.clone(),
            name: name.clone(),
            artists: artists.clone(),
            album,
            cover_url: String::new(),
            duration_ms,
            publish_date: String::new(),
            isrc: None,
        };
        self.songs.put(hash.clone(), song);
        SongSummary {
            id: hash.clone(),
            display_id: hash,
            name,
            artists,
        }
    }

    async fn list(
        &self,
        cx: &RequestCx,
        path: &str,
        key: &str,
        id: &str,
    ) -> Result<Vec<SongSummary>> {
        let v = self
            .get(
                cx,
                &format!("{MOBILE}/{path}"),
                &[
                    (key, id),
                    ("page", "1"),
                    ("pagesize", "500"),
                    ("plat", "0"),
                    ("version", "9108"),
                ],
            )
            .await?;
        Ok(v.o("data")
            .arr("info")
            .iter()
            .filter(|s| !s.s("hash").is_empty())
            .map(|s| {
                let (name, artists) = split_filename(&s.s("filename"));
                self.remember(
                    &s.s("hash"),
                    name,
                    artists,
                    s.s("album_name"),
                    s.i("duration") * 1000,
                )
            })
            .collect())
    }
}

#[async_trait]
impl MusicProvider for Kugou {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn search(
        &self,
        cx: &RequestCx,
        keyword: &str,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        let path = match kind {
            SearchKind::Song => "search/song",
            SearchKind::Album => "search/album",
            SearchKind::Playlist => "search/special",
        };
        let v = self
            .get(
                cx,
                &format!("{MOBILE}/{path}"),
                &[
                    ("format", "json"),
                    ("keyword", keyword),
                    ("page", "1"),
                    ("pagesize", "20"),
                    ("showtype", "1"),
                ],
            )
            .await?;
        let items = v
            .o("data")
            .arr("info")
            .iter()
            .map(|x| match kind {
                SearchKind::Song => {
                    let artists = split_artists(&x.s("singername"));
                    self.remember(
                        &x.s("hash"),
                        x.s("songname"),
                        artists.clone(),
                        x.s("album_name"),
                        x.i("duration") * 1000,
                    );
                    SearchItem::Song {
                        display_id: x.s("hash").to_uppercase(),
                        title: x.s("songname"),
                        artists,
                        album: x.s("album_name"),
                        duration_ms: x.i("duration") * 1000,
                    }
                }
                SearchKind::Album => SearchItem::Album {
                    display_id: x.s("albumid"),
                    name: x.s("albumname"),
                    artists: split_artists(&x.s("singername")),
                    song_count: x.i("songcount"),
                    publish_date: x.s("publishtime").chars().take(10).collect(),
                },
                SearchKind::Playlist => SearchItem::Playlist {
                    display_id: x.s("specialid"),
                    name: x.s("specialname"),
                    author: x.s("nickname"),
                    description: x.s("intro"),
                    play_count: x.i("playcount"),
                    song_count: x.i("songcount"),
                },
            })
            .filter(|i| !i.display_id().is_empty())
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
            let hash = id.to_uppercase();
            let r = async {
                let v = self
                    .get(
                        cx,
                        "http://m.kugou.com/app/i/getSongInfo.php",
                        &[("cmd", "playInfo"), ("hash", &hash)],
                    )
                    .await?;
                let known = self.songs.get(&hash);
                let name = v.s("songName");
                if name.is_empty() {
                    return known.ok_or(Error::SongNotExist);
                }
                let extra = v.o("extra");
                let duration = [
                    v.i("timeLength") * 1000,
                    extra.i("320timelength"),
                    extra.i("128timelength"),
                ]
                .into_iter()
                .find(|d| *d > 0)
                .or(known.as_ref().map(|k| k.duration_ms))
                .unwrap_or(0);
                Ok(Song {
                    provider: self.descriptor.id.clone(),
                    id: hash.clone(),
                    display_id: hash.clone(),
                    name,
                    artists: split_artists(&v.s("singerName")),
                    album: known.map(|k| k.album).unwrap_or_default(),
                    cover_url: v.s("imgUrl").replace("{size}", "480"),
                    duration_ms: duration,
                    publish_date: String::new(),
                    isrc: None,
                })
            }
            .await;
            out.push((id.clone(), r));
        }
        Ok(out)
    }

    async fn album(&self, cx: &RequestCx, id: &str) -> Result<Album> {
        let songs = self.list(cx, "album/song", "albumid", id).await?;
        if songs.is_empty() {
            return Err(Error::AlbumNotExist);
        }
        Ok(Album {
            id: id.to_owned(),
            name: String::new(),
            company: String::new(),
            description: String::new(),
            publish_date: String::new(),
            songs,
        })
    }

    async fn playlist(&self, cx: &RequestCx, id: &str) -> Result<Playlist> {
        let songs = self.list(cx, "special/song", "specialid", id).await?;
        if songs.is_empty() {
            return Err(Error::PlaylistNotExist);
        }
        Ok(Playlist {
            id: id.to_owned(),
            name: String::new(),
            author: String::new(),
            description: String::new(),
            songs,
        })
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, _verbatim: bool) -> Result<RawLyrics> {
        let keyword = format!("{} - {}", song.artists.join("、"), song.name);
        let duration = song.duration_ms.to_string();
        let found = self
            .get(
                cx,
                "https://lyrics.kugou.com/search",
                &[
                    ("ver", "1"),
                    ("man", "yes"),
                    ("client", "pc"),
                    ("keyword", &keyword),
                    ("duration", &duration),
                    ("hash", &song.display_id),
                ],
            )
            .await?;
        let Some(c) = found.arr("candidates").first() else {
            return Ok(RawLyrics::default());
        };
        let (id, key) = (c.s("id"), c.s("accesskey"));
        let v = self
            .get(
                cx,
                "https://lyrics.kugou.com/download",
                &[
                    ("ver", "1"),
                    ("client", "pc"),
                    ("id", &id),
                    ("accesskey", &key),
                    ("fmt", "krc"),
                    ("charset", "utf8"),
                ],
            )
            .await?;
        let krc = decrypt_krc(&v.s("content"))
            .ok_or_else(|| Error::api("cannot decrypt the Kugou lyric"))?;
        let (original, trans, roma) = split_krc(&krc);
        let opt = |s: String, f: LyricFormat| (!s.trim().is_empty()).then(|| LyricText::new(f, s));
        Ok(RawLyrics {
            original: opt(original, LyricFormat::Krc),
            translation: opt(trans, LyricFormat::Lrc),
            transliteration: opt(roma, LyricFormat::Lrc),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn encrypt(text: &str) -> String {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(text.as_bytes()).unwrap();
        let mut data = b"krc1".to_vec();
        data.extend(
            z.finish()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ KRC_KEY[i % 16]),
        );
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    #[test]
    fn krc_round_trip_and_language() {
        let lang = base64::engine::general_purpose::STANDARD.encode(
            r#"{"content":[{"language":0,"type":1,"lyricContent":[["The story"],["Yellow flower"]]},{"language":0,"type":0,"lyricContent":[["gu ","shi"],["huang ","hua"]]}],"version":1}"#,
        );
        let krc = format!(
            "\u{feff}[ti:晴天]\n[hash:x]\n[language:{lang}]\n[1000,1000]<0,500,0>故<500,500,0>事\n[2000,1000]<0,500,0>黄<500,500,0>花\n"
        );
        let text = decrypt_krc(&encrypt(&krc)).unwrap();
        assert_eq!(text, krc);
        let (orig, trans, roma) = split_krc(&text);
        assert_eq!(
            orig,
            "[1000,1000]<0,500,0>故<500,500,0>事\n[2000,1000]<0,500,0>黄<500,500,0>花"
        );
        assert_eq!(trans, "[00:01.000]The story\n[00:02.000]Yellow flower\n");
        assert_eq!(roma, "[00:01.000]gu shi\n[00:02.000]huang hua\n");
    }

    #[test]
    fn file_names() {
        assert_eq!(
            split_filename("周杰伦、费玉清 - 千里之外"),
            ("千里之外".into(), vec!["周杰伦".into(), "费玉清".into()])
        );
    }
}
