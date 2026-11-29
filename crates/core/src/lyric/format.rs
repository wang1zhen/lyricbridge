//! Validation of user-written timestamp formats. Port of `TimestampFormatValidator`.

use std::sync::LazyLock;

use regex::Regex;

static MS_RUN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("S+").unwrap());

/// Built-in LRC timestamp formats.
pub const LRC_PRESETS: &[&str] = &["[mm:ss.SSS]", "[mm:ss.SS]", "[mm:ss.S]", "[mm:ss]"];
/// Built-in SRT timestamp formats.
pub const SRT_PRESETS: &[&str] = &["HH:mm:ss,SSS", "HH:mm:ss.SSS"];
/// Tokens offered by the format editor.
pub const TOKENS: &[&str] = &["HH", "mm", "ss", "SSS", "SS", "S"];

/// Result of [`validate`]: an error makes the format unusable; a warning is only advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Validation {
    pub error_key: Option<&'static str>,
    pub warning_key: Option<&'static str>,
}

impl Validation {
    pub fn is_valid(&self) -> bool {
        self.error_key.is_none()
    }
}

pub fn validate(format: &str, is_lrc: bool) -> Validation {
    let err = |k| Validation {
        error_key: Some(k),
        warning_key: None,
    };
    if format.trim().is_empty() {
        return err("Settings.Timestamp.Error.Empty");
    }
    if !format.contains("mm") {
        return err("Settings.Timestamp.Error.Minutes");
    }
    if !format.contains("ss") {
        return err("Settings.Timestamp.Error.Seconds");
    }
    let runs: Vec<_> = MS_RUN_RE.find_iter(format).collect();
    if runs.len() > 1 || runs.iter().any(|r| r.len() > 3) {
        return err("Settings.Timestamp.Error.Milliseconds");
    }
    if is_lrc && !(format.starts_with('[') && format.ends_with(']')) {
        return Validation {
            error_key: None,
            warning_key: Some("Settings.Timestamp.Warn.LrcBrackets"),
        };
    }
    if !is_lrc && !format.contains("HH") {
        return Validation {
            error_key: None,
            warning_key: Some("Settings.Timestamp.Warn.SrtHours"),
        };
    }
    Validation::default()
}

/// Millisecond digits the format prints: 1, 2 or 3 (no `S` keeps full precision).
pub fn millisecond_digits(format: &str) -> usize {
    match MS_RUN_RE.find(format) {
        Some(run) if run.len() < 3 => run.len(),
        _ => 3,
    }
}

/// Inserts `token` at the selection (char offsets). A millisecond token replaces the existing millisecond run.
/// Returns the new text and the caret after the token.
pub fn insert_token(text: &str, token: &str, sel_start: usize, sel_end: usize) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut start = sel_start.min(sel_end).min(len);
    let mut end = sel_start.max(sel_end).min(len);
    if !token.is_empty()
        && token.chars().all(|c| c == 'S')
        && let Some(run) = MS_RUN_RE.find(text)
    {
        start = text[..run.start()].chars().count();
        end = start + run.as_str().chars().count();
    }
    let mut out: String = chars[..start].iter().collect();
    out.push_str(token);
    out.extend(&chars[end..]);
    (out, start + token.chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validator_table() {
        let cases: &[(&str, bool, Option<&str>, Option<&str>)] = &[
            ("[mm:ss.SSS]", true, None, None),
            ("HH:mm:ss,SSS", false, None, None),
            ("", true, Some("Settings.Timestamp.Error.Empty"), None),
            (
                "[ss.SSS]",
                true,
                Some("Settings.Timestamp.Error.Minutes"),
                None,
            ),
            (
                "[mm.SSS]",
                true,
                Some("Settings.Timestamp.Error.Seconds"),
                None,
            ),
            (
                "[mm:ss.SSSS]",
                true,
                Some("Settings.Timestamp.Error.Milliseconds"),
                None,
            ),
            (
                "[mm:ss.SS.S]",
                true,
                Some("Settings.Timestamp.Error.Milliseconds"),
                None,
            ),
            (
                "mm:ss.SS",
                true,
                None,
                Some("Settings.Timestamp.Warn.LrcBrackets"),
            ),
            (
                "mm:ss,SSS",
                false,
                None,
                Some("Settings.Timestamp.Warn.SrtHours"),
            ),
        ];
        for &(f, lrc, e, w) in cases {
            let v = validate(f, lrc);
            assert_eq!((v.error_key, v.warning_key), (e, w), "{f}");
        }
    }

    #[test]
    fn insert_token_table() {
        assert_eq!(insert_token("[mm:ss]", "HH", 1, 1), ("[HHmm:ss]".into(), 3));
        assert_eq!(
            insert_token("[mm:ss.SSS]", "SS", 1, 1),
            ("[mm:ss.SS]".into(), 9)
        );
        assert_eq!(
            insert_token("[mm:ss]", "SSS", 6, 6),
            ("[mm:ssSSS]".into(), 9)
        );
        assert_eq!(insert_token("[xx:ss]", "mm", 1, 3), ("[mm:ss]".into(), 3));
    }

    #[test]
    fn digits() {
        assert_eq!(millisecond_digits("[mm:ss.SS]"), 2);
        assert_eq!(millisecond_digits("[mm:ss]"), 3);
    }
}
