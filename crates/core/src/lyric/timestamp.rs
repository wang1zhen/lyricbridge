//! Lyric timestamps. Port of `LyricTimestamp` (MusicLyricsVO.cs).

use std::cmp::Ordering;

use crate::model::DotType;

/// A point in time in milliseconds. `-1` sorts before everything (kept for parity with the original).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Timestamp(pub i64);

impl Timestamp {
    pub fn ms(self) -> i64 {
        self.0
    }

    pub fn shifted(self, ms: i64) -> Self {
        Timestamp(self.0 + ms)
    }

    /// Parses `[mm:ss.SSS]`, `[mm:ss.SS]`, `[mm:ss]`, `[mm:ss:SSS]`, `[mm:ss:x.yyy]` or `[m]`.
    /// Anything that is not wrapped in brackets is `0`, and unparsable parts count as `0`.
    pub fn parse(text: &str) -> Self {
        let t = text;
        if t.trim().is_empty() || !t.starts_with('[') || !t.ends_with(']') || t.len() < 2 {
            return Timestamp(0);
        }
        let inner = &t[1..t.len() - 1];
        let split: Vec<&str> = inner.split(':').collect();
        let minute = to_int(split[0]);

        if split.len() == 1 {
            return Timestamp(minute * 60_000);
        }

        let (second, millis) = if split[1].contains('.') {
            let mut parts = split[1].split('.');
            let second = to_int(parts.next().unwrap_or(""));
            let millis = parts.next().map(scale_millis).unwrap_or(0);
            (second, millis)
        } else if split.len() > 2 && split[2].contains('.') {
            let second = to_int(split[1]);
            let millis = split[2].split('.').nth(1).map(scale_millis).unwrap_or(0);
            (second, millis)
        } else if split.len() > 2 {
            (to_int(split[1]), scale_millis(split[2]))
        } else {
            (to_int(split[1]), 0)
        };

        Timestamp((minute * 60 + second) * 1000 + millis)
    }

    /// Prints with a format such as `[mm:ss.SSS]` or `HH:mm:ss,SSS`.
    ///
    /// The precision is taken from the longest of `SSS` / `SS` / `S`; with fewer than 3 digits the value is
    /// truncated or rounded half up first (which may carry into seconds). Tokens are then replaced in the
    /// order `HH`, `mm`, `ss`, `SSS`, `SS`, `S`. Without `HH`, minutes are not wrapped at 60.
    pub fn format(self, format: &str, dot: DotType) -> String {
        let ms_digit = if format.contains("SSS") {
            3
        } else if format.contains("SS") {
            2
        } else if format.contains('S') {
            1
        } else {
            3
        };

        let mut offset = self.0;
        if ms_digit < 3 {
            let divisor = 10_i64.pow(3 - ms_digit);
            offset = match dot {
                DotType::Down => offset / divisor * divisor,
                DotType::HalfUp => (offset + divisor / 2) / divisor * divisor,
            };
        }

        let ms = offset % 1000;
        offset /= 1000;
        let minute = offset / 60;
        let second = offset - minute * 60;

        let mut out = format.to_owned();
        let actual_minute = if out.contains("HH") {
            let hour = minute / 60;
            out = out.replace("HH", &format!("{hour:02}"));
            minute % 60
        } else {
            minute
        };
        if out.contains("mm") {
            out = out.replace("mm", &format!("{actual_minute:02}"));
        }
        if out.contains("ss") {
            out = out.replace("ss", &format!("{second:02}"));
        }
        if out.contains("SSS") {
            out = out.replace("SSS", &format!("{ms:03}"));
        }
        if out.contains("SS") {
            out = out.replace("SS", &format!("{:02}", ms / 10));
        }
        if out.contains('S') {
            out = out.replace('S', &format!("{}", ms / 100));
        }
        out
    }

    /// The default intermediate format used when normalizing provider lyrics.
    pub fn format_default(self) -> String {
        self.format(DEFAULT_LRC_FORMAT, DotType::Down)
    }
}

/// Default LRC timestamp format.
pub const DEFAULT_LRC_FORMAT: &str = "[mm:ss.SSS]";
/// Default SRT timestamp format.
pub const DEFAULT_SRT_FORMAT: &str = "HH:mm:ss,SSS";

impl PartialOrd for Timestamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timestamp {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.0 == other.0 {
            Ordering::Equal
        } else if self.0 == -1 {
            Ordering::Less
        } else if other.0 == -1 {
            Ordering::Greater
        } else {
            self.0.cmp(&other.0)
        }
    }
}

/// `int.TryParse` with a default of 0.
fn to_int(s: &str) -> i64 {
    s.trim().parse::<i32>().map(i64::from).unwrap_or(0)
}

/// 1 digit is tenths, 2 digits hundredths, 3 or more digits milliseconds (extra digits dropped).
fn scale_millis(part: &str) -> i64 {
    match part.chars().count() {
        1 => to_int(part) * 100,
        2 => to_int(part) * 10,
        _ => {
            let first3: String = part.chars().take(3).collect();
            to_int(&first3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dot_formats() {
        for (input, ms) in [
            ("[00:00.000]", 0),
            ("[00:01.000]", 1000),
            ("[01:00.000]", 60000),
            ("[01:01.000]", 61000),
            ("[00:00.00]", 0),
            ("[00:00.0]", 0),
            ("[00:00]", 0),
            ("[01:01.50]", 61500),
            ("[01:01.5]", 61500),
        ] {
            assert_eq!(Timestamp::parse(input).ms(), ms, "{input}");
        }
    }

    #[test]
    fn parses_colon_formats() {
        for (input, ms) in [
            ("[00:00:000]", 0),
            ("[00:01:500]", 1500),
            ("[01:01:050]", 61050),
            ("[01:01:50]", 61500),
            ("[01:01:5]", 61500),
        ] {
            assert_eq!(Timestamp::parse(input).ms(), ms, "{input}");
        }
    }

    #[test]
    fn invalid_inputs_are_zero() {
        for input in [
            "",
            "[00:00.000",
            "00:00.000]",
            "00:00.000",
            "[00:00:00:000]",
            "[abc:def.ghi]",
        ] {
            assert_eq!(Timestamp::parse(input).ms(), 0, "{input}");
        }
    }

    #[test]
    fn minute_only() {
        assert_eq!(Timestamp::parse("[0]").ms(), 0);
        assert_eq!(Timestamp::parse("[1]").ms(), 60000);
        assert_eq!(Timestamp::parse("[10]").ms(), 600000);
    }

    #[test]
    fn add_and_compare() {
        let t = Timestamp(10000);
        assert_eq!(t.shifted(5000).ms(), 15000);
        assert_eq!(t.ms(), 10000);
        assert_eq!(Timestamp(1000).cmp(&Timestamp(2000)), Ordering::Less);
        assert_eq!(Timestamp(2000).cmp(&Timestamp(2000)), Ordering::Equal);
        assert_eq!(Timestamp(3000).cmp(&Timestamp(2000)), Ordering::Greater);
        assert_eq!(Timestamp(-1).cmp(&Timestamp(2000)), Ordering::Less);
        assert_eq!(Timestamp(2000).cmp(&Timestamp(-1)), Ordering::Greater);
    }

    #[test]
    fn prints() {
        for (ms, expected) in [
            (0, "[00:00.000]"),
            (1000, "[00:01.000]"),
            (61000, "[01:01.000]"),
            (61500, "[01:01.500]"),
        ] {
            assert_eq!(Timestamp(ms).format("[mm:ss.SSS]", DotType::Down), expected);
        }
        assert_eq!(
            Timestamp(61567).format("[mm:ss.SS]", DotType::Down),
            "[01:01.56]"
        );
        assert_eq!(
            Timestamp(61567).format("[mm:ss.SS]", DotType::HalfUp),
            "[01:01.57]"
        );
        assert_eq!(
            Timestamp(61567).format("[mm:ss.S]", DotType::Down),
            "[01:01.5]"
        );
        assert_eq!(
            Timestamp(61567).format("[mm:ss.S]", DotType::HalfUp),
            "[01:01.6]"
        );
        assert_eq!(
            Timestamp(3661000).format("[HH:mm:ss.SSS]", DotType::Down),
            "[01:01:01.000]"
        );
        assert_eq!(Timestamp(61567).format("[mm:ss]", DotType::Down), "[01:01]");
        assert_eq!(
            Timestamp(83456).format("[mm:ss.SS]", DotType::Down),
            "[01:23.45]"
        );
        assert_eq!(
            Timestamp(83456).format("[mm:ss.SS]", DotType::HalfUp),
            "[01:23.46]"
        );
        assert_eq!(
            Timestamp(83456).format("mm:ss.SS", DotType::Down),
            "01:23.45"
        );
        assert_eq!(
            Timestamp(5000).format("HH:mm:ss,SSS", DotType::Down),
            "00:00:05,000"
        );
    }
}
