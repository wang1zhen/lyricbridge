//! Writing lyric, cover and audio files. Port of `StorageService` and the naming helpers of `GlobalUtils`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::error::{Error, Result};
use crate::model::{Lyrics, OutputEncoding, OutputFormat, Song};
use crate::settings::{OutputSettings, Settings};

/// Encodes text for a lyric file (BOM included where the encoding has one).
pub fn encode(text: &str, encoding: OutputEncoding) -> Vec<u8> {
    match encoding {
        OutputEncoding::Utf8 => text.as_bytes().to_vec(),
        OutputEncoding::Utf8Bom => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(text.as_bytes());
            v
        }
        OutputEncoding::Utf16 => {
            let mut v = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        OutputEncoding::Utf32 => {
            let mut v = vec![0xFF, 0xFE, 0x00, 0x00];
            for c in text.chars() {
                v.extend_from_slice(&(c as u32).to_le_bytes());
            }
            v
        }
    }
}

/// Decodes a text file, honoring a UTF-8 / UTF-16 / UTF-32 BOM (UTF-8 otherwise).
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE, 0x00, 0x00]) {
        return rest
            .as_chunks::<4>()
            .0
            .iter()
            .filter_map(|c| char::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
            .collect();
    }
    if let Some((enc, len)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc
            .decode_without_bom_handling(&bytes[len..])
            .0
            .into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Writes a file through a temporary file in the same folder, then renames it into place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{file_name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

static FILL_LENGTH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$fillLength\([^\)]*\)").unwrap());

fn control_length(s: &str) -> String {
    if s.chars().count() > 128 {
        let head: String = s.chars().take(125).collect();
        format!("{head}...")
    } else {
        s.to_owned()
    }
}

/// `$fillLength(content,pad,length)` left-pads `content` with `pad` up to `length` characters.
fn resolve_fill_length(content: &str) -> String {
    let mut out = content.to_owned();
    for m in FILL_LENGTH_RE.find_iter(content) {
        let raw = m.as_str();
        let (Some(l), Some(r)) = (raw.find('('), raw.find(')')) else {
            continue;
        };
        let args: Vec<&str> = raw[l + 1..r].split(',').collect();
        if args.len() != 3 {
            continue;
        }
        let Ok(target) = args[2].trim().parse::<usize>() else {
            continue;
        };
        let keyword: Vec<char> = args[1].chars().collect();
        if keyword.is_empty() {
            continue;
        }
        let mut res: Vec<char> = args[0].chars().collect();
        while res.len() < target {
            let diff = target - res.len();
            let pad: Vec<char> = if diff < keyword.len() {
                keyword[..diff].to_vec()
            } else {
                keyword.clone()
            };
            res.splice(0..0, pad);
        }
        out = out.replace(raw, &res.into_iter().collect::<String>());
    }
    out
}

/// Characters not allowed in file names (the Windows set, applied on every platform so names are portable).
fn is_invalid_file_char(c: char) -> bool {
    matches!(c, '"' | '<' | '>' | '|' | ':' | '*' | '?' | '\\' | '/') || (c as u32) < 32
}

/// Replaces characters that cannot appear in file names with look-alikes.
pub fn safe_filename(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !is_invalid_file_char(c) {
            out.push(c);
            continue;
        }
        match c {
            '"' => out.push_str("''"),
            '<' => out.push('\u{02c2}'),
            '>' => out.push('\u{02c3}'),
            '|' => out.push('\u{2223}'),
            ':' => out.push('-'),
            '*' => out.push('\u{2217}'),
            '\\' | '/' => out.push('\u{2044}'),
            '\0' | '\u{0c}' | '?' => {}
            '\t' | '\n' | '\r' | '\u{0b}' => out.push(' '),
            _ => out.push('_'),
        }
    }
    out
}

/// File name (without extension) shared by a song's lyrics, audio and cover.
pub fn output_stem(song: &Song, index: usize, output: &OutputSettings) -> String {
    let mut artists: &[String] = &song.artists;
    if output.singer_limit > 0 && artists.len() > output.singer_limit as usize {
        artists = &artists[..output.singer_limit as usize];
    }
    let name = output
        .file_name_template
        .replace("${index}", &index.to_string())
        .replace("${id}", &song.display_id)
        .replace("${name}", &control_length(&song.name))
        .replace(
            "${singer}",
            &control_length(&artists.join(&output.singer_separator)),
        )
        .replace("${album}", &control_length(&song.album));
    safe_filename(&resolve_fill_length(&name))
}

pub fn lyric_extension(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::Lrc => "lrc",
        OutputFormat::Srt => "srt",
    }
}

/// `stem.ext` for one document, `stem-0.ext`, `stem-1.ext`… for several.
pub fn lyric_file_names(stem: &str, count: usize, format: OutputFormat) -> Vec<String> {
    let ext = lyric_extension(format);
    if count == 1 {
        vec![format!("{stem}.{ext}")]
    } else {
        (0..count).map(|i| format!("{stem}-{i}.{ext}")).collect()
    }
}

fn normalize_suffix_pattern(p: &str) -> String {
    if p.trim().is_empty() {
        " ({n})".into()
    } else if p.contains("{n}") {
        p.to_owned()
    } else {
        format!("{p}{{n}}")
    }
}

/// Applies the file-conflict setting: with "append number", an existing `name.ext` becomes `name (1).ext`…
pub fn resolve_conflict(folder: &Path, desired: &str, output: &OutputSettings) -> PathBuf {
    let desired_path = folder.join(desired);
    if output.conflict == crate::model::FileConflict::Overwrite || !desired_path.exists() {
        return desired_path;
    }
    let p = Path::new(desired);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let pattern = normalize_suffix_pattern(&output.conflict_suffix);
    for n in 1..=100_000 {
        let suffix: String = pattern
            .replace("{n}", &n.to_string())
            .chars()
            .map(|c| if is_invalid_file_char(c) { '_' } else { c })
            .collect();
        let candidate = folder.join(format!("{stem}{suffix}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    desired_path
}

/// Why a song's lyrics should not be saved, if they should not.
pub fn skip_reason(lyrics: &Lyrics, settings: &Settings) -> Option<Error> {
    if lyrics.is_empty() {
        Some(Error::LyricNotExist)
    } else if lyrics.is_pure_music() && settings.output.skip_pure_music {
        Some(Error::PureMusicSkipped)
    } else {
        None
    }
}

/// Writes rendered lyric documents into `folder`; returns the written paths.
pub fn write_lyric_files(
    folder: &Path,
    stem: &str,
    documents: &[String],
    settings: &Settings,
) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(folder)
        .map_err(|e| Error::StorageFolder(format!("{}: {e}", folder.display())))?;
    let names = lyric_file_names(stem, documents.len(), settings.lyrics.format);
    let mut written = Vec::with_capacity(names.len());
    for (name, doc) in names.iter().zip(documents) {
        let path = resolve_conflict(folder, name, &settings.output);
        let text = settings.output.line_ending.apply(doc);
        write_atomic(&path, &encode(&text, settings.output.encoding))?;
        written.push(path);
    }
    Ok(written)
}

/// Image extension from a cover URL.
pub fn image_ext(url: &str) -> &'static str {
    let lower = url.to_lowercase();
    if lower.contains(".png") {
        "png"
    } else if lower.contains(".webp") {
        "webp"
    } else if lower.contains(".bmp") {
        "bmp"
    } else {
        "jpg"
    }
}

/// Audio extension from the URL, then the MIME type; `mp3` by default.
pub fn audio_ext(url: &str, mime: Option<&str>) -> &'static str {
    let lower = url.to_lowercase();
    for ext in ["flac", "wav", "m4a", "aac", "ogg", "mp3"] {
        if lower.contains(&format!(".{ext}")) {
            return ext;
        }
    }
    match mime.map(|m| m.to_lowercase()).as_deref() {
        Some("audio/flac") => "flac",
        Some("audio/wav" | "audio/x-wav") => "wav",
        Some("audio/mp4") => "m4a",
        Some("audio/aac") => "aac",
        Some("audio/ogg") => "ogg",
        _ => "mp3",
    }
}

/// Downloads the cover next to the lyrics as `stem-cover.ext`.
pub async fn download_cover(
    http: &reqwest::Client,
    song: &Song,
    folder: &Path,
    stem: &str,
    settings: &Settings,
) -> Result<PathBuf> {
    if song.cover_url.trim().is_empty() {
        return Err(Error::Unsupported("cover"));
    }
    let bytes = http
        .get(&song.cover_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let path = resolve_conflict(
        folder,
        &format!("{stem}-cover.{}", image_ext(&song.cover_url)),
        &settings.output,
    );
    tokio::fs::create_dir_all(folder).await?;
    tokio::fs::write(&path, &bytes).await?;
    Ok(path)
}

/// Downloads audio from `link` as `stem.ext`.
pub async fn download_audio(
    http: &reqwest::Client,
    link: &str,
    folder: &Path,
    stem: &str,
    settings: &Settings,
) -> Result<PathBuf> {
    let resp = http.get(link).send().await?.error_for_status()?;
    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_owned());
    let ext = audio_ext(link, mime.as_deref());
    let bytes = resp.bytes().await?;
    let path = resolve_conflict(folder, &format!("{stem}.{ext}"), &settings.output);
    tokio::fs::create_dir_all(folder).await?;
    tokio::fs::write(&path, &bytes).await?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FileConflict;
    use crate::provider::ProviderId;

    fn song() -> Song {
        Song {
            provider: ProviderId::NETEASE,
            id: "123".into(),
            display_id: "123".into(),
            name: "测试歌曲123".into(),
            artists: vec!["歌手甲".into(), "歌手乙".into()],
            album: "测试专辑".into(),
            cover_url: String::new(),
            duration_ms: 0,
            publish_date: String::new(),
            isrc: None,
        }
    }

    #[test]
    fn encodings_write_preamble() {
        assert_eq!(encode("a", OutputEncoding::Utf8), b"a");
        assert_eq!(
            encode("a", OutputEncoding::Utf8Bom),
            [0xEF, 0xBB, 0xBF, b'a']
        );
        assert_eq!(encode("a", OutputEncoding::Utf16), [0xFF, 0xFE, b'a', 0]);
        assert_eq!(
            encode("a", OutputEncoding::Utf32),
            [0xFF, 0xFE, 0, 0, b'a', 0, 0, 0]
        );
        for enc in OutputEncoding::ALL {
            assert_eq!(
                decode(&encode("你好 [00:01.000]", *enc)),
                "你好 [00:01.000]"
            );
        }
    }

    #[test]
    fn output_names() {
        let mut o = OutputSettings::default();
        assert_eq!(output_stem(&song(), 1, &o), "测试歌曲123 - 歌手甲,歌手乙");
        o.file_name_template = "$fillLength(${index},0,3)_${id}_${name}_${singer}_${album}".into();
        o.singer_separator = "+".into();
        o.singer_limit = 1;
        assert_eq!(
            output_stem(&song(), 1, &o),
            "001_123_测试歌曲123_歌手甲_测试专辑"
        );
        assert_eq!(safe_filename("a/b:c?\"d\""), "a⁄b-c''d''");
    }

    #[test]
    fn conflict_policy() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.lrc"), "old").unwrap();
        let mut o = OutputSettings::default();
        assert_eq!(
            resolve_conflict(dir.path(), "x.lrc", &o),
            dir.path().join("x.lrc")
        );
        o.conflict = FileConflict::AppendNumber;
        for (suffix, expected) in [
            (" ({n})", "x (1).lrc"),
            ("_copy", "x_copy1.lrc"),
            ("", "x (1).lrc"),
        ] {
            o.conflict_suffix = suffix.into();
            assert_eq!(
                resolve_conflict(dir.path(), "x.lrc", &o),
                dir.path().join(expected)
            );
        }
    }

    #[test]
    fn split_files_and_extensions() {
        assert_eq!(
            lyric_file_names("s", 2, OutputFormat::Lrc),
            vec!["s-0.lrc", "s-1.lrc"]
        );
        assert_eq!(lyric_file_names("s", 1, OutputFormat::Srt), vec!["s.srt"]);
        assert_eq!(audio_ext("https://x/a.flac?x=1", None), "flac");
        assert_eq!(audio_ext("https://x/a", Some("audio/mp4")), "m4a");
        assert_eq!(audio_ext("https://x/a", None), "mp3");
        assert_eq!(image_ext("https://x/a.PNG"), "png");
    }

    #[test]
    fn writes_files_with_line_endings() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.output.line_ending = crate::model::LineEnding::Crlf;
        s.output.encoding = OutputEncoding::Utf8Bom;
        s.lyrics.format = crate::model::OutputFormat::Lrc;
        let written = write_lyric_files(
            dir.path(),
            "song",
            &["[00:01.000]a\n[00:02.000]b".into()],
            &s,
        )
        .unwrap();
        assert_eq!(written, vec![dir.path().join("song.lrc")]);
        let bytes = std::fs::read(&written[0]).unwrap();
        assert_eq!(bytes, b"\xEF\xBB\xBF[00:01.000]a\r\n[00:02.000]b");
    }
}
