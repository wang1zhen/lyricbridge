//! Migu Music (咪咕音乐).
//!
//! * Search: the app API `app.c.nf.migu.cn/MIGUM2.0/v1.0/content/search_all.do`.
//! * Song details: `c.musicapp.migu.cn/MIGUM2.0/v1.0/content/resourceinfo.do`.
//! * Lyrics: plain files linked from those responses — LRC (`lrcUrl`), translation TRC (`trcUrl`) and
//!   word-timed MRC (`mrcUrl`).
//!
//! MRC is hex text of an XXTEA variant working on 64-bit words; the plaintext is UTF-16LE in the QRC layout
//! `[start,dur]word(start,dur)…`. The algorithm and key were worked out by the community (LDDC,
//! Lyrics Companion); this is an independent implementation.
//!
//! Songs are identified by their `copyrightId`.

use async_trait::async_trait;
use lyricbridge_core::model::*;
use lyricbridge_core::provider::*;
use lyricbridge_core::{Error, Result};
use serde_json::Value;

use crate::memo::Memo;
use crate::util::{Json, names, parse_json, text};

const DELTA: i64 = 0x9E37_79B9;
const MRC_KEY: [i64; 4] = [
    27303562373562475,
    18014862372307051,
    22799692160172081,
    34058940340699235,
];

#[inline]
fn mix(cur: i64, prev: i64, sum: i64, key: i64) -> i64 {
    let a = (cur ^ sum).wrapping_add(prev ^ key);
    let b = ((prev >> 5) ^ cur.wrapping_shl(2)).wrapping_add((cur >> 3) ^ prev.wrapping_shl(4));
    a ^ b
}

fn rounds_sum(n: usize) -> i64 {
    (6 + 52 / n as i64).wrapping_mul(DELTA)
}

/// Decrypts MRC hex text. Text that is already plain (starts with `[`) is returned unchanged.
pub fn decrypt_mrc(hex: &str) -> Option<String> {
    let hex = hex.trim();
    if hex.starts_with('[') {
        return Some(hex.to_owned());
    }
    let n = hex.len() / 16;
    if n < 2 || !hex.len().is_multiple_of(16) {
        return None;
    }
    let mut v: Vec<i64> = (0..n)
        .map(|i| u64::from_str_radix(&hex[i * 16..i * 16 + 16], 16).map(|x| x as i64))
        .collect::<Result<_, _>>()
        .ok()?;
    let mut sum = rounds_sum(n);
    let mut last = v[0];
    while sum != 0 {
        let e = ((sum as u64 >> 2) & 3) as usize;
        for p in (1..n).rev() {
            last = v[p].wrapping_sub(mix(last, v[p - 1], sum, MRC_KEY[(p & 3) ^ e]));
            v[p] = last;
        }
        last = v[0].wrapping_sub(mix(last, v[n - 1], sum, MRC_KEY[e]));
        v[0] = last;
        sum = sum.wrapping_sub(DELTA);
    }
    // Each little-endian 64-bit word holds four UTF-16LE code units.
    let units: Vec<u16> = v
        .iter()
        .flat_map(|x| (0..4).map(move |k| (*x as u64 >> (16 * k)) as u16))
        .collect();
    Some(String::from_utf16_lossy(&units).replace(['\0', '\u{feff}'], ""))
}

/// Inverse of [`decrypt_mrc`] (tests).
pub fn encrypt_mrc(text: &str) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    while !units.len().is_multiple_of(4) || units.len() < 8 {
        units.push(0);
    }
    let mut v: Vec<i64> = (0..units.len() / 4)
        .map(|w| {
            (0..4).fold(0u64, |acc, k| {
                acc | (u64::from(units[w * 4 + k]) << (16 * k))
            }) as i64
        })
        .collect();
    let n = v.len();
    let rounds = 6 + 52 / n;
    let mut sum: i64 = 0;
    let mut z = v[n - 1];
    for _ in 0..rounds {
        sum = sum.wrapping_add(DELTA);
        let e = ((sum as u64 >> 2) & 3) as usize;
        for p in 0..n {
            let y = v[(p + 1) % n];
            v[p] = v[p].wrapping_add(mix(y, z, sum, MRC_KEY[(p & 3) ^ e]));
            z = v[p];
        }
    }
    v.iter().map(|x| format!("{:016x}", *x as u64)).collect()
}

/// Drops Migu's header lines (`[ti:]`, `歌曲名`, `@migu music@`) and zero-length credit lines.
fn strip_meta(text: &str) -> String {
    text.lines()
        .filter(|l| {
            let t = l.trim();
            let body = match (t.starts_with('['), t.find(']')) {
                (true, Some(i)) => t[i + 1..].trim(),
                _ => t,
            };
            !(t.starts_with("[0,0]")
                || body.starts_with("歌曲名")
                || body.starts_with("歌手名")
                || body.eq_ignore_ascii_case("@migu music@"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Default)]
struct LyricUrls {
    lrc: String,
    mrc: String,
    trc: String,
}

pub struct Migu {
    descriptor: ProviderDescriptor,
    songs: Memo,
    urls: Memo<LyricUrls>,
}

impl Default for Migu {
    fn default() -> Self {
        Self::new()
    }
}

fn last_img(v: &[Value]) -> String {
    v.iter()
        .rev()
        .map(|i| i.s("img"))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

impl Migu {
    pub fn new() -> Self {
        Self {
            descriptor: ProviderDescriptor {
                id: ProviderId::from_static("migu"),
                name_key: "Provider.Migu",
                name: "Migu Music",
                website: Some("https://music.migu.cn/"),
                song_page_template: "https://music.migu.cn/v3/music/song/{id}",
                link: LinkSpec {
                    host: "migu.cn",
                    keywords: &[(SearchKind::Song, "song/")],
                    id_rule: IdRule::Alphanumeric,
                },
                capabilities: Capabilities {
                    search_kinds: &[SearchKind::Song],
                    lookup_kinds: &[SearchKind::Song],
                    song_link: false,
                    verbatim: true,
                    translation: true,
                    transliteration: false,
                    isrc: false,
                },
                auth: AuthKind::None,
            },
            songs: Memo::default(),
            urls: Memo::default(),
        }
    }

    async fn get_json(&self, cx: &RequestCx, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        parse_json(&text(cx.http.get(url).query(query).send().await?).await?)
    }

    async fn get_text(&self, cx: &RequestCx, url: &str) -> Result<String> {
        if url.is_empty() {
            return Ok(String::new());
        }
        text(cx.http.get(url).send().await?).await
    }

    fn remember(&self, id: &str, song: Song, urls: LyricUrls) {
        self.songs.put(id, song);
        self.urls.put(id, urls);
    }

    async fn resource(&self, cx: &RequestCx, id: &str) -> Result<(Song, LyricUrls)> {
        if let (Some(s), Some(u)) = (self.songs.get(id), self.urls.get(id)) {
            return Ok((s, u));
        }
        let v = self
            .get_json(
                cx,
                "https://c.musicapp.migu.cn/MIGUM2.0/v1.0/content/resourceinfo.do",
                &[("copyrightId", id), ("resourceType", "2")],
            )
            .await?;
        let r = v
            .arr("resource")
            .first()
            .cloned()
            .ok_or(Error::SongNotExist)?;
        if r.s("songName").is_empty() {
            return Err(Error::SongNotExist);
        }
        let song = Song {
            provider: self.descriptor.id.clone(),
            id: id.to_owned(),
            display_id: id.to_owned(),
            name: r.s("songName"),
            artists: r
                .s("singer")
                .split(['|', '、', ','])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            album: r.s("album"),
            cover_url: last_img(r.arr("albumImgs")),
            duration_ms: 0,
            publish_date: String::new(),
            isrc: None,
        };
        let urls = LyricUrls {
            lrc: r.s("lrcUrl"),
            mrc: r.s("mrcUrl"),
            trc: r.s("trcUrl"),
        };
        self.remember(id, song.clone(), urls.clone());
        Ok((song, urls))
    }
}

#[async_trait]
impl MusicProvider for Migu {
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
            .get_json(
                cx,
                "https://app.c.nf.migu.cn/MIGUM2.0/v1.0/content/search_all.do",
                &[
                    ("ua", "Android_migu"),
                    ("version", "5.0.1"),
                    ("text", keyword),
                    ("pageNo", "1"),
                    ("pageSize", "20"),
                    ("searchSwitch", r#"{"song":1}"#),
                ],
            )
            .await?;
        let items = v
            .o("songResultData")
            .arr("result")
            .iter()
            .filter(|x| !x.s("copyrightId").is_empty())
            .map(|x| {
                let id = x.s("copyrightId");
                let album = x
                    .arr("albums")
                    .first()
                    .map(|a| a.s("name"))
                    .unwrap_or_default();
                let artists = names(x.arr("singers"));
                let song = Song {
                    provider: self.descriptor.id.clone(),
                    id: id.clone(),
                    display_id: id.clone(),
                    name: x.s("name"),
                    artists: artists.clone(),
                    album: album.clone(),
                    cover_url: last_img(x.arr("imgItems")),
                    duration_ms: 0,
                    publish_date: String::new(),
                    isrc: None,
                };
                self.remember(
                    &id,
                    song,
                    LyricUrls {
                        lrc: x.s("lyricUrl"),
                        mrc: x.s("mrcurl"),
                        trc: x.s("trcUrl"),
                    },
                );
                SearchItem::Song {
                    display_id: id,
                    title: x.s("name"),
                    artists,
                    album,
                    duration_ms: 0,
                }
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
            out.push((id.clone(), self.resource(cx, id).await.map(|(s, _)| s)));
        }
        Ok(out)
    }

    async fn lyrics(&self, cx: &RequestCx, song: &Song, verbatim: bool) -> Result<RawLyrics> {
        let (_, urls) = self.resource(cx, &song.display_id).await?;
        let original = if verbatim && !urls.mrc.is_empty() {
            let hex = self.get_text(cx, &urls.mrc).await?;
            let plain =
                decrypt_mrc(&hex).ok_or_else(|| Error::api("cannot decrypt the Migu MRC lyric"))?;
            Some(LyricText::new(LyricFormat::Qrc, strip_meta(&plain)))
        } else {
            let lrc = self.get_text(cx, &urls.lrc).await?;
            (!lrc.trim().is_empty()).then(|| LyricText::lrc(strip_meta(&lrc)))
        };
        let trc = self.get_text(cx, &urls.trc).await?;
        Ok(RawLyrics {
            original,
            translation: (!trc.trim().is_empty()).then(|| LyricText::lrc(strip_meta(&trc))),
            transliteration: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mrc_round_trip() {
        let text =
            "[ti:晴天]\n[5309,898]编(5309,249)曲(5558,150)：周(5708,150)杰(5858,199)伦(6057,150)\n";
        let hex = encrypt_mrc(text);
        assert_eq!(hex.len() % 16, 0);
        assert_eq!(decrypt_mrc(&hex).as_deref(), Some(text));
        assert_eq!(decrypt_mrc("[0,0]plain").as_deref(), Some("[0,0]plain"));
    }

    #[test]
    fn meta_lines_are_dropped() {
        let t = "[00:00.00]歌曲名 晴天\n[0,0]晴(0,0)\n@migu music@\n[00:29.26]故事的小黄花";
        assert_eq!(strip_meta(t), "[00:29.26]故事的小黄花");
    }
}
