//! One lyric line. Port of `LyricLineVo` (MusicLyricsVO.cs).

use std::sync::LazyLock;

use regex::Regex;

use super::timestamp::Timestamp;
use crate::model::DotType;

/// `[mm:ss]`, `[mm:ss.SSS]` or `[mm:ss:SSS]` anywhere in a text.
pub static TIMESTAMP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d+:\d+(?:[.:]\d+)?]").unwrap());
/// `[start,duration]` line prefix of word-timed formats.
pub static VERBATIM_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d+,\d+\]").unwrap());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub ts: Timestamp,
    pub content: String,
}

impl LyricLine {
    pub fn new(content: impl Into<String>, ts: Timestamp) -> Self {
        Self {
            ts,
            content: content.into(),
        }
    }

    /// Parses a raw line. When the line contains a timestamp (or a `[start,dur]` prefix) anywhere, everything
    /// up to the first `]` is the timestamp and the rest is the content; otherwise the timestamp is 0.
    ///
    /// Only the first leading timestamp is consumed, so `[00:01][00:05]text` keeps `[00:05]` in the content
    /// (the original application behaves the same way).
    pub fn parse(line: &str) -> Self {
        if (VERBATIM_PREFIX_RE.is_match(line) || TIMESTAMP_RE.is_match(line))
            && let Some(index) = line.find(']')
        {
            return Self {
                ts: Timestamp::parse(&line[..=index]),
                content: line[index + 1..].to_owned(),
            };
        }
        Self {
            ts: Timestamp(0),
            content: line.to_owned(),
        }
    }

    /// Splits inline word timestamps: the text before the first inline timestamp keeps the line's timestamp,
    /// then each inline timestamp starts a segment.
    pub fn split(&self) -> Vec<LyricLine> {
        let matches: Vec<_> = TIMESTAMP_RE.find_iter(&self.content).collect();
        if matches.is_empty() {
            return vec![self.clone()];
        }
        let mut out = Vec::with_capacity(matches.len() + 1);
        out.push(LyricLine::new(&self.content[..matches[0].start()], self.ts));
        for (i, m) in matches.iter().enumerate() {
            let end = matches.get(i + 1).map_or(self.content.len(), |n| n.start());
            out.push(LyricLine::new(
                &self.content[m.end()..end],
                Timestamp::parse(m.as_str()),
            ));
        }
        out
    }

    /// Blank content or a lone `//` (NetEase's placeholder for an empty translation).
    pub fn is_illegal(&self) -> bool {
        let trimmed = self.content.trim();
        trimmed.is_empty() || trimmed == "//"
    }

    pub fn print(&self, format: &str, dot: DotType) -> String {
        format!("{}{}", self.ts.format(format, dot), self.content.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_split() {
        let line = LyricLine::parse("[00:01.000]你[00:01.500]好[00:02.000]");
        assert_eq!(line.ts.ms(), 1000);
        assert_eq!(line.content, "你[00:01.500]好[00:02.000]");
        let parts = line.split();
        assert_eq!(parts.len(), 3);
        assert_eq!((parts[0].ts.ms(), parts[0].content.as_str()), (1000, "你"));
        assert_eq!((parts[1].ts.ms(), parts[1].content.as_str()), (1500, "好"));
        assert_eq!((parts[2].ts.ms(), parts[2].content.as_str()), (2000, ""));
    }

    #[test]
    fn metadata_lines_have_zero_timestamp() {
        let line = LyricLine::parse("[ti:title]");
        assert_eq!(line.ts.ms(), 0);
        assert_eq!(line.content, "[ti:title]");
        assert!(LyricLine::parse("[00:01.00] // ").is_illegal());
    }
}
