//! Converts provider lyric formats into plain LRC with `[mm:ss.SSS]` timestamps.
//!
//! Port of `VerbatimLyricUtils` (NetEase YRC, QQ QRC, Soda KRC). Lines are joined with `\n`; the original used
//! `Environment.NewLine`, which the renderer treats the same way.

use std::sync::LazyLock;

use regex::Regex;

use super::line::{LyricLine, VERBATIM_PREFIX_RE};
use super::pipeline::split_lines;
use super::timestamp::Timestamp;
use crate::model::{LyricFormat, LyricText, Lyrics, RawLyrics};
use crate::provider::ProviderId;

static NETEASE_WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\d+,\d+,\d+\)").unwrap());
static QQ_WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d+),(\d+)\)").unwrap());
static KRC_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
static KRC_WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(\d+),(\d+),\d+>").unwrap());

fn ts(ms: i64) -> String {
    Timestamp(ms).format_default()
}

fn parse_i64(s: &str) -> i64 {
    s.trim().parse().unwrap_or(0)
}

/// Converts one lyric text to LRC.
pub fn to_lrc(text: &LyricText, verbatim: bool) -> String {
    match text.format {
        LyricFormat::Lrc | LyricFormat::Plain => text.text.clone(),
        LyricFormat::NeteaseYrc => netease_yrc(&text.text),
        LyricFormat::Qrc => {
            if verbatim {
                qrc_verbatim(&text.text)
            } else {
                qrc_to_lines(&text.text)
            }
        }
        LyricFormat::Krc => krc(&text.text, verbatim),
        LyricFormat::Ttml => ttml(&text.text, verbatim),
    }
}

/// Normalizes everything a provider returned.
pub fn normalize(
    provider: ProviderId,
    raw: &RawLyrics,
    duration_ms: i64,
    verbatim: bool,
) -> Lyrics {
    let conv = |t: &Option<LyricText>| t.as_ref().map(|t| to_lrc(t, verbatim)).unwrap_or_default();
    Lyrics {
        provider,
        original: conv(&raw.original),
        translation: conv(&raw.translation),
        transliteration: conv(&raw.transliteration),
        duration_ms,
    }
}

/// NetEase YRC → word-timed LRC: `[1000,1000](1000,500,0)你(1500,500,0)好` →
/// `[00:01.000]你[00:01.500]好[00:02.000]`. Lines without the prefix (credits JSON) pass through.
pub fn netease_yrc(input: &str) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for origin in split_lines(input) {
        let mut line = origin.to_owned();
        if let Some(prefix) = VERBATIM_PREFIX_RE.find(&line) {
            let prefix_text = prefix.as_str().to_owned();
            line = line[prefix.end()..].to_owned();
            while let Some(m) = NETEASE_WORD_RE.find(&line) {
                let time_str = m.as_str().to_owned();
                let start = parse_i64(time_str[1..].split(',').next().unwrap_or("0"));
                line = line.replace(&time_str, &ts(start));
            }
            let mut parts = prefix_text.trim_matches(['[', ']']).split(',');
            let start = parse_i64(parts.next().unwrap_or("0"));
            let dur = parse_i64(parts.next().unwrap_or("0"));
            line.push_str(&ts(start + dur));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// QQ QRC → word-timed LRC. The time of each word follows it: `[1000,1000]你(1000,500)好(1500,500)` →
/// `[00:01.000]你[00:01.500]好[00:02.000]`. Lines that do not end with `)` (headers) are dropped.
pub fn qrc_verbatim(input: &str) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in split_lines(input) {
        let line = line.as_str();
        if !line.ends_with(')') {
            continue;
        }
        let matches: Vec<_> = QQ_WORD_RE.captures_iter(line).collect();
        if matches.is_empty() {
            out.push_str(line);
        } else {
            let mut content_start = 0;
            for (i, caps) in matches.iter().enumerate() {
                let whole = caps.get(0).unwrap();
                let start = parse_i64(&caps[1]);
                let mut content = line[content_start..whole.start()].to_owned();
                if i == 0 {
                    content = LyricLine::parse(&content).content;
                }
                content_start = whole.end();
                out.push_str(&ts(start));
                out.push_str(&content);
                if i == matches.len() - 1 {
                    out.push_str(&ts(start + parse_i64(&caps[2])));
                }
            }
        }
        out.push('\n');
    }
    out
}

/// QQ QRC → line-timed LRC. Word timings are removed and, when the line has a duration, an empty line-clear
/// cue is added at its end (the "ignore empty lines" setting decides whether it stays).
pub fn qrc_to_lines(input: &str) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in split_lines(input) {
        let line = line.as_str();
        if let Some(m) = VERBATIM_PREFIX_RE.find(line) {
            let mut parts = m.as_str().trim_matches(['[', ']']).split(',');
            let start = parse_i64(parts.next().unwrap_or("0"));
            let dur = parse_i64(parts.next().unwrap_or("0"));
            // The original slices by the prefix length, assuming the prefix starts the line.
            let rest: String = line.chars().skip(m.as_str().chars().count()).collect();
            let content = QQ_WORD_RE.replace_all(&rest, "");
            out.push_str(&ts(start));
            out.push_str(&content);
            out.push('\n');
            if dur > 0 && !content.trim().is_empty() {
                out.push_str(&ts(start + dur));
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Soda Music KRC: `[1470,4370]<0,270,0>醉<270,200,0>卧` with word offsets relative to the line start.
pub fn krc(input: &str, verbatim: bool) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in split_lines(input) {
        let line = line.as_str();
        let Some(prefix) = KRC_PREFIX_RE.captures(line) else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let start = parse_i64(&prefix[1]);
        let end = start + parse_i64(&prefix[2]);
        let body = &line[prefix.get(0).unwrap().end()..];

        if !verbatim {
            let content = KRC_WORD_RE.replace_all(body, "");
            out.push_str(&ts(start));
            out.push_str(&content);
            out.push('\n');
            if end > start && !content.trim().is_empty() {
                out.push_str(&ts(end));
                out.push('\n');
            }
            continue;
        }

        let words: Vec<_> = KRC_WORD_RE.captures_iter(body).collect();
        if words.is_empty() {
            out.push_str(&ts(start));
            out.push_str(body);
            out.push_str(&ts(end));
            out.push('\n');
            continue;
        }
        let first = words[0].get(0).unwrap();
        if first.start() > 0 {
            out.push_str(&ts(start));
            out.push_str(&body[..first.start()]);
        }
        for (i, w) in words.iter().enumerate() {
            let whole = w.get(0).unwrap();
            let text_end = words
                .get(i + 1)
                .map_or(body.len(), |n| n.get(0).unwrap().start());
            out.push_str(&ts(start + parse_i64(&w[1])));
            out.push_str(&body[whole.end()..text_end]);
        }
        out.push_str(&ts(end));
        out.push('\n');
    }
    out
}

static TTML_P_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<p\b([^>]*)>(.*?)</p>"#).unwrap());
static TTML_SPAN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<span\b([^>]*)>(.*?)</span>"#).unwrap());
static TTML_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\b(begin|end)\s*=\s*"([^"]*)""#).unwrap());
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());

fn ttml_time(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(sec) = s.strip_suffix('s') {
        return sec.parse::<f64>().ok().map(|v| (v * 1000.0).round() as i64);
    }
    let parts: Vec<&str> = s.split(':').collect();
    let secs: f64 = parts.last()?.parse().ok()?;
    let mut total = secs;
    let mut mul = 60.0;
    for p in parts.iter().rev().skip(1) {
        total += p.parse::<f64>().ok()? * mul;
        mul *= 60.0;
    }
    Some((total * 1000.0).round() as i64)
}

fn ttml_attrs(attrs: &str) -> (Option<i64>, Option<i64>) {
    let mut begin = None;
    let mut end = None;
    for c in TTML_ATTR_RE.captures_iter(attrs) {
        let v = ttml_time(&c[2]);
        if &c[1] == "begin" {
            begin = v;
        } else {
            end = v;
        }
    }
    (begin, end)
}

fn xml_text(s: &str) -> String {
    html_escape::decode_html_entities(&TAG_RE.replace_all(s, "")).into_owned()
}

/// Minimal TTML (`<p begin end>` with optional `<span begin end>` syllables) → LRC, for future providers
/// such as Apple Music.
pub fn ttml(input: &str, verbatim: bool) -> String {
    let mut out = String::new();
    for p in TTML_P_RE.captures_iter(input) {
        let (begin, end) = ttml_attrs(&p[1]);
        let Some(begin) = begin else { continue };
        let body = &p[2];
        let spans: Vec<_> = TTML_SPAN_RE.captures_iter(body).collect();
        if verbatim && !spans.is_empty() {
            if ttml_attrs(&spans[0][1]).0.is_none() {
                out.push_str(&ts(begin));
            }
            let mut last_end = end;
            for s in &spans {
                let (sb, se) = ttml_attrs(&s[1]);
                if let Some(sb) = sb {
                    out.push_str(&ts(sb));
                }
                out.push_str(&xml_text(&s[2]));
                if se.is_some() {
                    last_end = se;
                }
            }
            if let Some(e) = last_end {
                out.push_str(&ts(e));
            }
        } else {
            out.push_str(&ts(begin));
            out.push_str(xml_text(body).trim());
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netease_word_timing() {
        assert_eq!(
            netease_yrc("[1000,1000](1000,500,0)你(1500,500,0)好"),
            "[00:01.000]你[00:01.500]好[00:02.000]\n"
        );
    }

    #[test]
    fn qq_word_timing() {
        let input = "[1000,1000]你(1000,500)好(1500,500)";
        assert_eq!(qrc_to_lines(input), "[00:01.000]你好\n[00:02.000]\n");
        assert_eq!(
            qrc_verbatim(input),
            "[00:01.000]你[00:01.500]好[00:02.000]\n"
        );
    }

    #[test]
    fn soda_krc() {
        let input = "[ti:x]\n[1470,4370]<0,270,0>醉<270,200,0>卧";
        assert_eq!(
            krc(input, true),
            "[ti:x]\n[00:01.470]醉[00:01.740]卧[00:05.840]\n"
        );
        assert_eq!(krc(input, false), "[ti:x]\n[00:01.470]醉卧\n[00:05.840]\n");
    }

    #[test]
    fn ttml_lines_and_syllables() {
        let input = r#"<tt><body><div><p begin="00:01.000" end="00:02.500"><span begin="1.0s" end="1.5s">Hel</span><span begin="1.5s" end="2.5s">lo</span></p><p begin="0:00:03.000" end="0:00:04.000">World &amp; you</p></div></body></tt>"#;
        assert_eq!(
            ttml(input, false),
            "[00:01.000]Hello\n[00:03.000]World & you\n"
        );
        assert_eq!(
            ttml(input, true),
            "[00:01.000]Hel[00:01.500]lo[00:02.500]\n[00:03.000]World & you\n"
        );
    }
}
