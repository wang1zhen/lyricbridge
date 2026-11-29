//! LRC ↔ SRT. Port of `SrtUtils`.

use std::sync::LazyLock;

use regex::Regex;

use super::line::LyricLine;
use super::pipeline::split_lines;
use super::timestamp::Timestamp;
use crate::error::{Error, Result};
use crate::model::DotType;

static SRT_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(\d{1,2}):(\d{2}):(\d{2})[,.](\d{1,3})\s*$").unwrap());

/// Builds SRT cues. Each cue ends where the next one starts; lines that share a start time share an end;
/// the last cue ends at `duration_ms`.
pub fn lrc_to_srt(lines: &[LyricLine], format: &str, dot: DotType, duration_ms: i64) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut index = 1;
    let mut add = |start: Timestamp, end: Timestamp, content: &str| {
        out.push_str(&format!(
            "{index}\n{} --> {}\n{content}\n\n",
            start.format(format, dot),
            end.format(format, dot)
        ));
        index += 1;
    };
    let duration = Timestamp(duration_ms);

    if lines.len() == 1 {
        add(lines[0].ts, duration, &lines[0].content);
        return out;
    }

    let n = lines.len();
    let mut i = 0;
    while i < n - 1 {
        let (start, next) = (&lines[i], &lines[i + 1]);
        match start.ts.cmp(&next.ts) {
            std::cmp::Ordering::Greater => add(start.ts, duration, &start.content),
            std::cmp::Ordering::Equal => {
                let mut end = duration;
                let mut j = i + 1;
                loop {
                    j += 1;
                    if j >= n {
                        break;
                    }
                    if lines[j].ts.cmp(&start.ts).is_eq() {
                        continue;
                    }
                    if lines[j].ts.cmp(&start.ts).is_gt() {
                        end = lines[j].ts;
                    }
                    break;
                }
                while i < j {
                    add(lines[i].ts, end, &lines[i].content);
                    i += 1;
                }
                // `i` now points at the first line after the group; compensate the loop increment.
                i -= 1;
            }
            std::cmp::Ordering::Less => add(start.ts, next.ts, &start.content),
        }
        i += 1;
    }
    if i < n {
        let last = &lines[n - 1];
        add(last.ts, duration, &last.content);
    }
    out
}

fn parse_srt_time(text: &str) -> Result<i64> {
    let c = SRT_TIME_RE
        .captures(text)
        .ok_or_else(|| Error::InvalidSrtTimestamp(text.to_owned()))?;
    let num = |i: usize| c[i].parse::<i64>().unwrap_or(0);
    let ms_text = &c[4];
    let ms = match ms_text.len() {
        1 => num(4) * 100,
        2 => num(4) * 10,
        _ => ms_text[..3].parse::<i64>().unwrap_or(0),
    };
    Ok((num(1) * 3600 + num(2) * 60 + num(3)) * 1000 + ms)
}

/// Parses SRT cues (the end time is ignored), sorts them and prints LRC lines.
pub fn srt_to_lrc(text: &str, format: &str, dot: DotType) -> Result<String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    for block in normalized.split("\n\n").filter(|b| !b.is_empty()) {
        let rows: Vec<&str> = block
            .split('\n')
            .filter(|r| !r.is_empty())
            .map(str::trim)
            .collect();
        if rows.len() < 2 {
            continue;
        }
        let range_row = if rows[0].contains("-->") { 0 } else { 1 };
        if range_row >= rows.len() || !rows[range_row].contains("-->") {
            continue;
        }
        let range: Vec<&str> = rows[range_row].split("-->").map(str::trim).collect();
        if range.len() != 2 {
            continue;
        }
        let start = parse_srt_time(range[0])?;
        let content = rows[range_row + 1..].join(" ").trim().to_owned();
        lines.push(LyricLine::new(content, Timestamp(start)));
    }
    lines.sort_by_key(|l| l.ts.ms());
    Ok(lines
        .iter()
        .map(|l| l.print(format, dot))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Converts an LRC document to SRT for the format converter: inline word timestamps become separate cues and
/// the last cue lasts 3 seconds.
pub fn convert_lrc_document_to_srt(text: &str, format: &str, dot: DotType) -> String {
    let mut lines: Vec<LyricLine> = split_lines(text)
        .iter()
        .flat_map(|l| LyricLine::parse(l).split())
        .filter(|l| l.ts.ms() >= 0)
        .collect();
    lines.sort_by_key(|l| l.ts.ms());
    let duration = lines.iter().map(|l| l.ts.ms()).max().unwrap_or(0) + 3000;
    lrc_to_srt(&lines, format, dot, duration)
}

/// Converts a whole document between LRC and SRT (identity when the formats are the same).
pub fn convert(
    text: &str,
    from: crate::model::OutputFormat,
    to: crate::model::OutputFormat,
    lrc_format: &str,
    srt_format: &str,
    dot: DotType,
) -> Result<String> {
    use crate::model::OutputFormat;
    match (from, to) {
        (a, b) if a == b => Ok(text.to_owned()),
        (OutputFormat::Lrc, OutputFormat::Srt) => {
            Ok(convert_lrc_document_to_srt(text, srt_format, dot))
        }
        _ => srt_to_lrc(text, lrc_format, dot),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LRC: &str = "[mm:ss.SSS]";
    const SRT: &str = "HH:mm:ss,SSS";

    #[test]
    fn srt_import() {
        for (input, expected) in [
            ("", ""),
            (" \r\n ", ""),
            (
                "1\n00:00:01,500 --> 00:00:02,000\nhello",
                "[00:01.500]hello",
            ),
            ("00:00:01.5 --> 00:00:02.0\nhello", "[00:01.500]hello"),
            (
                "1\r\n00:00:01,05 --> 00:00:02,000\r\nhello\r\nworld",
                "[00:01.050]hello world",
            ),
            ("1\r00:00:01,005 --> 00:00:02,000\r你好", "[00:01.005]你好"),
            ("malformed block", ""),
        ] {
            assert_eq!(
                srt_to_lrc(input, LRC, DotType::Down).unwrap(),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn srt_import_sorts_and_rejects_invalid() {
        let input =
            "2\n00:00:03,000 --> 00:00:04,000\nlater\n\n1\n00:00:01,000 --> 00:00:02,000\nearlier";
        assert_eq!(
            srt_to_lrc(input, LRC, DotType::Down).unwrap(),
            "[00:01.000]earlier\n[00:03.000]later"
        );
        assert!(srt_to_lrc("1\ninvalid --> 00:00:02,000\nhello", LRC, DotType::Down).is_err());
    }

    #[test]
    fn lrc_export_round_trip() {
        let cues = vec![
            LyricLine::new("first", Timestamp(1000)),
            LyricLine::new("second", Timestamp(3000)),
        ];
        let result = lrc_to_srt(&cues, SRT, DotType::Down, 5000);
        assert_eq!(
            result,
            "1\n00:00:01,000 --> 00:00:03,000\nfirst\n\n2\n00:00:03,000 --> 00:00:05,000\nsecond\n\n"
        );
        assert_eq!(
            srt_to_lrc(&result, LRC, DotType::Down).unwrap(),
            "[00:01.000]first\n[00:03.000]second"
        );
    }

    #[test]
    fn simultaneous_cues_share_end() {
        let cues = vec![
            LyricLine::new("原文", Timestamp(1000)),
            LyricLine::new("translation", Timestamp(1000)),
            LyricLine::new("next", Timestamp(3000)),
        ];
        let out = lrc_to_srt(&cues, SRT, DotType::Down, 5000);
        assert_eq!(out.matches("00:00:01,000 --> 00:00:03,000").count(), 2);
        assert!(out.contains("00:00:03,000 --> 00:00:05,000"));
        assert_eq!(out.matches("-->").count(), 3);
    }

    #[test]
    fn trailing_equal_group_is_not_duplicated() {
        let cues = vec![
            LyricLine::new("a", Timestamp(1000)),
            LyricLine::new("b", Timestamp(2000)),
            LyricLine::new("c", Timestamp(2000)),
        ];
        let out = lrc_to_srt(&cues, SRT, DotType::Down, 5000);
        assert_eq!(out.matches("-->").count(), 3);
        assert_eq!(out.matches("00:00:02,000 --> 00:00:05,000").count(), 2);
    }

    #[test]
    fn empty_exports_empty() {
        assert!(lrc_to_srt(&[], SRT, DotType::Down, 5000).is_empty());
    }
}
