//! Turns normalized [`Lyrics`] into output documents. Port of `LyricUtils.GetOutputContent`.
//!
//! Deliberate differences from the original (everything else matches it, including its quirks):
//! * sorting is stable and lines are never mutated in place;
//! * machine-translated lines take their timestamps from the list that was translated;
//! * lines are joined with `\n` (the storage layer applies the configured line ending).

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::lang::detect_language;
use super::line::{LyricLine, TIMESTAMP_RE};
use super::srt::lrc_to_srt;
use super::timestamp::{DEFAULT_LRC_FORMAT, DEFAULT_SRT_FORMAT, Timestamp};
use crate::error::Result;
use crate::model::{
    ChineseConvert, DotType, Language, LyricKind, LyricLayout, Lyrics, OutputFormat, TransLostRule,
    VerbatimMode,
};
use crate::provider::ProviderId;

/// Everything that controls how lyrics are rendered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderOptions {
    pub format: OutputFormat,
    pub lrc_timestamp_format: String,
    pub srt_timestamp_format: String,
    pub dot: DotType,
    pub verbatim: VerbatimMode,
    pub layout: LyricLayout,
    pub merge_separator: String,
    /// With [`LyricLayout::Isolated`], write each lyric kind to its own document.
    pub separate_isolated: bool,
    /// Lyric kinds to output, in order.
    pub kinds: Vec<LyricKind>,
    /// Drop blank (and `//`) lines of the original lyric.
    pub ignore_empty: bool,
    pub lost_rule: TransLostRule,
    /// Tolerance in ms when matching translation lines to original lines.
    pub match_tolerance_ms: i64,
    pub chinese: ChineseConvert,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            format: OutputFormat::Lrc,
            lrc_timestamp_format: DEFAULT_LRC_FORMAT.into(),
            srt_timestamp_format: DEFAULT_SRT_FORMAT.into(),
            dot: DotType::Down,
            verbatim: VerbatimMode::Off,
            layout: LyricLayout::Stagger,
            merge_separator: String::new(),
            separate_isolated: false,
            kinds: vec![LyricKind::Origin, LyricKind::OriginTrans],
            ignore_empty: true,
            lost_rule: TransLostRule::Ignore,
            // Sources such as QQ Music time translations a few dozen ms off the original line.
            match_tolerance_ms: 300,
            chinese: ChineseConvert::Keep,
        }
    }
}

impl RenderOptions {
    pub fn timestamp_format(&self) -> &str {
        match self.format {
            OutputFormat::Srt => &self.srt_timestamp_format,
            OutputFormat::Lrc => &self.lrc_timestamp_format,
        }
    }
}

/// Machine translation used for [`LyricKind::Chinese`] / [`LyricKind::English`] when the source has no
/// translation in that language.
#[async_trait]
pub trait Translator: Send + Sync {
    fn supports(&self, from: Language, to: Language) -> bool;
    async fn translate(
        &self,
        inputs: &[String],
        from: Language,
        to: Language,
    ) -> Result<Vec<String>>;
}

/// Provider-specific handling of lyric texts.
#[derive(Debug, Clone, Copy, Default)]
pub struct LyricQuirks {
    /// A line equal to one of these ends the header: everything before it is dropped.
    pub header_end_lines: &'static [&'static str],
    /// A line starting with one of these ends the header.
    pub header_end_prefixes: &'static [&'static str],
    /// Placeholder lyrics of instrumental tracks.
    pub pure_music_markers: &'static [&'static str],
}

/// Quirks of the built-in providers. Other providers have none.
pub fn quirks_for(provider: &ProviderId) -> LyricQuirks {
    match provider.as_str() {
        "qq" => LyricQuirks {
            header_end_lines: &["[offset:0]"],
            header_end_prefixes: &["[kana:"],
            pure_music_markers: &["此歌曲为没有填词的纯音乐，请您欣赏"],
        },
        "netease" => LyricQuirks {
            pure_music_markers: &["纯音乐，请欣赏"],
            ..Default::default()
        },
        _ => LyricQuirks::default(),
    }
}

/// Splits a text into trimmed, non-empty lines. `\r\n` is a line break; a lone `\r` is removed.
pub fn split_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .replace('\r', "")
        .split('\n')
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Parses an LRC text into lines, dropping provider headers and (optionally) blank lines.
pub fn split_lrc(text: &str, provider: &ProviderId, ignore_empty: bool) -> Vec<LyricLine> {
    let quirks = quirks_for(provider);
    let mut out = Vec::new();
    for line in split_lines(text) {
        if quirks.header_end_lines.contains(&line.as_str())
            || quirks
                .header_end_prefixes
                .iter()
                .any(|p| line.starts_with(p))
        {
            out.clear();
            continue;
        }
        let mut parsed = LyricLine::parse(&line);
        if parsed.is_illegal() {
            if ignore_empty {
                continue;
            }
            parsed.content.clear();
        }
        out.push(parsed);
    }
    out
}

/// Merges two timestamp-sorted lists; on equal timestamps `a` comes first.
fn sort_merge(a: &[LyricLine], b: &[LyricLine]) -> Vec<LyricLine> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].ts.cmp(&b[j].ts).is_gt() {
            out.push(b[j].clone());
            j += 1;
        } else {
            out.push(a[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// Merges two lists and joins lines that share a timestamp with `separator`.
fn merge_lrc(a: &[LyricLine], b: &[LyricLine], separator: &str) -> Vec<LyricLine> {
    let c = sort_merge(a, b);
    let mut out: Vec<LyricLine> = Vec::with_capacity(c.len());
    for (i, line) in c.iter().enumerate() {
        if i > 0 && c[i - 1].ts.ms() == line.ts.ms() {
            let last = out.last_mut().expect("first line is always pushed");
            last.content.push_str(separator);
            last.content.push_str(&line.content);
        } else {
            out.push(line.clone());
        }
    }
    out
}

/// Aligns translation lines to the original: exact timestamp matches first, then (with a tolerance) the
/// nearest original timestamps around each unmatched line; finally applies the missing-translation rule.
pub fn align_translation(
    origin: &[LyricLine],
    base: &[LyricLine],
    tolerance: i64,
    lost_rule: TransLostRule,
) -> Vec<LyricLine> {
    let mut remaining: BTreeMap<i64, &LyricLine> = BTreeMap::new();
    for line in origin {
        remaining.insert(line.ts.ms(), line);
    }

    let mut trans: Vec<LyricLine> = base.to_vec();
    let mut unmatched = Vec::new();
    for (i, line) in base.iter().enumerate() {
        if remaining.remove(&line.ts.ms()).is_none() {
            unmatched.push(i);
        }
    }

    if tolerance != 0 && !origin.is_empty() {
        let last_origin = origin[origin.len() - 1].ts.ms();
        for &i in &unmatched {
            let ts = base[i].ts.ms();
            let start = (if i == 0 { 0 } else { trans[i - 1].ts.ms() + 1 }).max(ts - tolerance);
            let end = if i == base.len() - 1 {
                ts.max(last_origin)
            } else {
                trans[i + 1].ts.ms() - 1
            };
            let end = end.min(ts + tolerance);
            if start > end {
                continue;
            }
            let keys: Vec<i64> = remaining.range(start..=end).map(|(k, _)| *k).collect();
            for k in &keys {
                remaining.remove(k);
            }
            if let Some(&k) = keys.last() {
                trans[i] = LyricLine::new(base[i].content.clone(), Timestamp(k));
            }
        }
    }

    if lost_rule != TransLostRule::Ignore {
        for (ts, line) in remaining {
            let content = if lost_rule == TransLostRule::FillOrigin {
                line.content.clone()
            } else {
                String::new()
            };
            trans.push(LyricLine::new(content, Timestamp(ts)));
        }
    }

    trans.sort_by_key(|a| a.ts);
    trans
}

/// Pinyin with tone marks, syllables separated by spaces; other text is kept.
pub fn to_pinyin_text(text: &str) -> String {
    use pinyin::ToPinyin;
    let mut tokens: Vec<String> = Vec::new();
    let mut other = String::new();
    for c in text.chars() {
        match c.to_pinyin() {
            Some(p) => {
                if !other.trim().is_empty() {
                    tokens.push(other.trim().to_owned());
                }
                other.clear();
                tokens.push(p.with_tone().to_owned());
            }
            None => other.push(c),
        }
    }
    if !other.trim().is_empty() {
        tokens.push(other.trim().to_owned());
    }
    tokens.join(" ")
}

fn to_pinyin(lines: &[LyricLine], lost_rule: TransLostRule) -> Vec<LyricLine> {
    lines
        .iter()
        .filter_map(|l| {
            if l.is_illegal() {
                (lost_rule != TransLostRule::Ignore).then(|| LyricLine::new("", l.ts))
            } else {
                Some(LyricLine::new(to_pinyin_text(&l.content), l.ts))
            }
        })
        .collect()
}

fn kind_of_language(lang: Language) -> LyricKind {
    match lang {
        Language::Chinese => LyricKind::Chinese,
        Language::English => LyricKind::English,
        _ => LyricKind::OriginTrans,
    }
}

fn language_of_kind(kind: LyricKind) -> Language {
    match kind {
        LyricKind::Chinese => Language::Chinese,
        LyricKind::English => Language::English,
        _ => Language::Other,
    }
}

/// Builds the line list of every requested lyric kind except a lone original.
async fn lyric_kinds(
    origin: &[LyricLine],
    lyrics: &Lyrics,
    opts: &RenderOptions,
    translator: Option<&dyn Translator>,
) -> Result<Vec<Vec<LyricLine>>> {
    let mut result = Vec::new();
    if origin.is_empty() {
        return Ok(result);
    }

    let base_trans = split_lrc(&lyrics.translation, &lyrics.provider, true);
    let trans = align_translation(origin, &base_trans, opts.match_tolerance_ms, opts.lost_rule);

    let origin_lang = detect_language(origin.iter().map(|l| l.content.as_str()));
    let trans_lang = detect_language(trans.iter().map(|l| l.content.as_str()));

    let mut origin_added = false;
    for &kind in &opts.kinds {
        match kind {
            LyricKind::Origin => {
                if !origin_added {
                    result.push(origin.to_vec());
                    origin_added = true;
                }
            }
            LyricKind::OriginTrans => result.push(trans.clone()),
            LyricKind::Transliteration => {
                let base = split_lrc(&lyrics.transliteration, &lyrics.provider, true);
                result.push(align_translation(
                    origin,
                    &base,
                    opts.match_tolerance_ms,
                    opts.lost_rule,
                ));
            }
            LyricKind::Pinyin => {
                if origin_lang == Language::Chinese {
                    result.push(to_pinyin(origin, opts.lost_rule));
                }
            }
            LyricKind::Chinese | LyricKind::English => {
                if kind_of_language(origin_lang) == kind {
                    continue;
                }
                if kind_of_language(trans_lang) == kind {
                    if !opts.kinds.contains(&LyricKind::OriginTrans) {
                        result.push(trans.clone());
                    }
                    continue;
                }
                let Some(translator) = translator else {
                    continue;
                };
                let target = language_of_kind(kind);
                let source: Option<(&[LyricLine], Language)> =
                    if translator.supports(origin_lang, target) {
                        Some((origin, origin_lang))
                    } else if !trans.is_empty() && translator.supports(trans_lang, target) {
                        Some((&trans, trans_lang))
                    } else {
                        None
                    };
                if let Some((lines, from)) = source {
                    let inputs: Vec<String> = lines.iter().map(|l| l.content.clone()).collect();
                    let outputs = translator.translate(&inputs, from, target).await?;
                    result.push(
                        lines
                            .iter()
                            .zip(outputs)
                            .map(|(l, text)| LyricLine::new(text, l.ts))
                            .collect(),
                    );
                }
            }
        }
    }
    Ok(result)
}

/// Builds the line lists of the output documents.
pub async fn format_lyric(
    lyrics: &Lyrics,
    opts: &RenderOptions,
    translator: Option<&dyn Translator>,
) -> Result<Vec<Vec<LyricLine>>> {
    let mut res = Vec::new();
    if opts.kinds.is_empty() {
        return Ok(res);
    }
    let origin = split_lrc(&lyrics.original, &lyrics.provider, opts.ignore_empty);
    if opts.kinds == [LyricKind::Origin] {
        res.push(origin);
        return Ok(res);
    }

    let lists = lyric_kinds(&origin, lyrics, opts, translator).await?;
    let mut single: Vec<LyricLine> = Vec::new();
    match opts.layout {
        LyricLayout::Stagger => {
            for each in &lists {
                single = sort_merge(&single, each);
            }
        }
        LyricLayout::Isolated => {
            if opts.separate_isolated {
                res.extend(lists);
            } else {
                for each in lists {
                    single.extend(each);
                }
            }
        }
        LyricLayout::Merge => {
            for each in &lists {
                single = merge_lrc(&single, each, &opts.merge_separator);
            }
        }
    }
    if !single.is_empty() {
        res.push(single);
    }
    Ok(res)
}

/// Re-renders inline word timestamps with the output format.
fn format_sub_lines(lines: Vec<LyricLine>, format: &str, dot: DotType) -> Vec<LyricLine> {
    lines
        .into_iter()
        .map(|line| {
            let mut s = String::new();
            for seg in line.split() {
                s.push_str(&seg.ts.format(format, dot));
                s.push_str(&seg.content);
            }
            LyricLine::parse(&s)
        })
        .collect()
}

/// `[00:04.260]遠[00:04.940]い` → `[00:04.260]<00:04.260>遠<00:04.940>い` (enhanced LRC, "A2").
pub fn to_a2(line: &str) -> String {
    if line.trim().is_empty() {
        return line.to_owned();
    }
    let mut result = String::new();
    let mut last = 0;
    let mut first = true;
    for m in TIMESTAMP_RE.find_iter(line) {
        let time = m.as_str().trim_matches(['[', ']']);
        result.push_str(&line[last..m.start()]);
        if first {
            result.push('[');
            result.push_str(time);
            result.push(']');
            first = false;
        }
        result.push('<');
        result.push_str(time);
        result.push('>');
        last = m.end();
    }
    if first {
        return line.to_owned();
    }
    result.push_str(&line[last..]);
    result
}

/// Simplified / Traditional Chinese conversion.
pub fn convert_chinese(text: &str, rule: ChineseConvert) -> String {
    match rule {
        ChineseConvert::Keep => text.to_owned(),
        ChineseConvert::Simplified => zhconv::zhconv(text, zhconv::Variant::ZhHans),
        ChineseConvert::Traditional => zhconv::zhconv(text, zhconv::Variant::ZhHant),
    }
}

/// Renders lyrics into output documents (one per output file).
pub async fn render(
    lyrics: &Lyrics,
    opts: &RenderOptions,
    translator: Option<&dyn Translator>,
) -> Result<Vec<String>> {
    let format = opts.timestamp_format().to_owned();
    let mut lists = format_lyric(lyrics, opts, translator).await?;
    if opts.verbatim != VerbatimMode::Off {
        lists = lists
            .into_iter()
            .map(|l| format_sub_lines(l, &format, opts.dot))
            .collect();
    }

    // Untimed lyrics (plain text from some sources) are printed without `[00:00.000]` on every line.
    let untimed = !lyrics.original.trim().is_empty() && !TIMESTAMP_RE.is_match(&lyrics.original);

    Ok(lists
        .iter()
        .map(|list| {
            let text = match opts.format {
                OutputFormat::Srt => lrc_to_srt(list, &format, opts.dot, lyrics.duration_ms),
                OutputFormat::Lrc if untimed => list
                    .iter()
                    .map(|l| l.content.trim().to_owned())
                    .collect::<Vec<_>>()
                    .join("\n"),
                OutputFormat::Lrc => list
                    .iter()
                    .map(|l| {
                        let printed = l.print(&format, opts.dot);
                        if opts.verbatim == VerbatimMode::A2 {
                            to_a2(&printed)
                        } else {
                            printed
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            convert_chinese(&text, opts.chinese)
        })
        .collect())
}

/// [`render`] without machine translation, for previews that must not touch the network.
pub fn render_offline(lyrics: &Lyrics, opts: &RenderOptions) -> Vec<String> {
    futures::executor::block_on(render(lyrics, opts, None)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> RenderOptions {
        RenderOptions::default()
    }

    fn lyrics(original: &str, translation: &str) -> Lyrics {
        Lyrics {
            provider: ProviderId::NETEASE,
            original: original.into(),
            translation: translation.into(),
            ..Default::default()
        }
    }

    fn single(v: Vec<String>) -> String {
        assert_eq!(v.len(), 1, "expected one document, got {v:?}");
        v.into_iter().next().unwrap()
    }

    #[test]
    fn bilingual_layouts() {
        let l = lyrics(
            "[00:01.000]hello\n[00:02.000]world",
            "[00:01.000]你好\n[00:02.000]世界",
        );
        for (layout, expected) in [
            (
                LyricLayout::Stagger,
                "[00:01.000]hello\n[00:01.000]你好\n[00:02.000]world\n[00:02.000]世界",
            ),
            (
                LyricLayout::Merge,
                "[00:01.000]hello / 你好\n[00:02.000]world / 世界",
            ),
            (
                LyricLayout::Isolated,
                "[00:01.000]hello\n[00:02.000]world\n[00:01.000]你好\n[00:02.000]世界",
            ),
        ] {
            let o = RenderOptions {
                layout,
                merge_separator: " / ".into(),
                ..opts()
            };
            assert_eq!(single(render_offline(&l, &o)), expected, "{layout:?}");
        }
    }

    #[test]
    fn isolated_separate_files() {
        let o = RenderOptions {
            layout: LyricLayout::Isolated,
            separate_isolated: true,
            ..opts()
        };
        assert_eq!(
            render_offline(&lyrics("[00:01.000]hello", "[00:01.000]你好"), &o),
            vec!["[00:01.000]hello", "[00:01.000]你好"]
        );
    }

    #[test]
    fn missing_chinese_translation_keeps_origin() {
        let o = RenderOptions {
            kinds: vec![LyricKind::Chinese, LyricKind::Origin],
            ..opts()
        };
        assert_eq!(
            single(render_offline(&lyrics("[00:01.000]这是中文歌词", ""), &o)),
            "[00:01.000]这是中文歌词"
        );
    }

    #[test]
    fn missing_translation_policy() {
        for (rule, expected) in [
            (TransLostRule::Ignore, ""),
            (TransLostRule::EmptyLine, "[00:01.000]"),
            (TransLostRule::FillOrigin, "[00:01.000]hello"),
        ] {
            let o = RenderOptions {
                kinds: vec![LyricKind::OriginTrans],
                lost_rule: rule,
                ..opts()
            };
            assert_eq!(
                render_offline(&lyrics("[00:01.000]hello", ""), &o).join(""),
                expected,
                "{rule:?}"
            );
        }
    }

    #[test]
    fn translation_tolerance() {
        for (tol, expected) in [(0, "[00:01.020]你好"), (20, "[00:01.000]你好")] {
            let o = RenderOptions {
                kinds: vec![LyricKind::OriginTrans],
                match_tolerance_ms: tol,
                ..opts()
            };
            assert_eq!(
                single(render_offline(
                    &lyrics("[00:01.000]hello", "[00:01.020]你好"),
                    &o
                )),
                expected
            );
        }
    }

    #[test]
    fn chinese_conversion() {
        for (rule, text, expected) in [
            (ChineseConvert::Simplified, "音樂", "音乐"),
            (ChineseConvert::Traditional, "音乐", "音樂"),
            (ChineseConvert::Keep, "音樂", "音樂"),
        ] {
            let o = RenderOptions {
                kinds: vec![LyricKind::Origin],
                chinese: rule,
                ..opts()
            };
            assert_eq!(
                single(render_offline(
                    &lyrics(&format!("[00:01.000]{text}"), ""),
                    &o
                )),
                format!("[00:01.000]{expected}")
            );
        }
    }

    #[test]
    fn transliteration_uses_its_own_text() {
        let mut l = lyrics("[00:01.000]こんにちは", "");
        l.transliteration = "[00:01.000]konnichiwa".into();
        let o = RenderOptions {
            kinds: vec![LyricKind::Transliteration],
            ..opts()
        };
        assert_eq!(single(render_offline(&l, &o)), "[00:01.000]konnichiwa");
    }

    #[test]
    fn empty_selection_produces_nothing() {
        let o = RenderOptions {
            kinds: vec![],
            ..opts()
        };
        assert!(render_offline(&lyrics("[00:01.000]x", ""), &o).is_empty());
    }

    #[test]
    fn empty_line_policy() {
        for (ignore, expected) in [
            (true, "[00:02.000]hello"),
            (false, "[00:01.000]\n[00:02.000]hello"),
        ] {
            let o = RenderOptions {
                kinds: vec![LyricKind::Origin],
                ignore_empty: ignore,
                ..opts()
            };
            assert_eq!(
                single(render_offline(
                    &lyrics("[00:01.000]\n[00:02.000]hello", ""),
                    &o
                )),
                expected
            );
        }
    }

    #[test]
    fn qq_line_end_cues_follow_empty_line_setting() {
        let qq = "[32775,1625]I (32775,268)don't (33043,397)wanna (33440,216)talk(33656,744)\n\
                  [36707,2941]About (36707,677)things (37384,552)we've (37936,224)gone (38160,344)through(38504,1144)\n\
                  [40626,6251]Though (40626,272)it's (40898,225)hurting (41123,504)me (41627,705)now (44229,639)it's (44868,264)history(45132,1745)";
        let common = super::super::normalize::qrc_to_lines(qq);
        let l = Lyrics {
            provider: ProviderId::QQ,
            original: common,
            ..Default::default()
        };
        let cases = [
            (
                false,
                "[00:32.775]I don't wanna talk\n[00:34.400]\n[00:36.707]About things we've gone through\n[00:39.648]\n[00:40.626]Though it's hurting me now it's history\n[00:46.877]",
            ),
            (
                true,
                "[00:32.775]I don't wanna talk\n[00:36.707]About things we've gone through\n[00:40.626]Though it's hurting me now it's history",
            ),
        ];
        for (ignore, expected) in cases {
            let o = RenderOptions {
                kinds: vec![LyricKind::Origin],
                ignore_empty: ignore,
                ..opts()
            };
            assert_eq!(single(render_offline(&l, &o)), expected);
        }
    }

    #[test]
    fn qq_header_is_removed() {
        let l = Lyrics {
            provider: ProviderId::QQ,
            original: "[ti:header]\n[offset:0]\n[00:01.000]hello".into(),
            ..Default::default()
        };
        let o = RenderOptions {
            kinds: vec![LyricKind::Origin],
            ..opts()
        };
        assert_eq!(single(render_offline(&l, &o)), "[00:01.000]hello");
    }

    #[test]
    fn pure_music_detection() {
        let mut l = Lyrics {
            provider: ProviderId::NETEASE,
            original: "[00:00.000]纯音乐，请欣赏".into(),
            ..Default::default()
        };
        assert!(l.is_pure_music());
        l.translation = "translation".into();
        assert!(!l.is_pure_music());
        let q = Lyrics {
            provider: ProviderId::QQ,
            original: "[00:00.000]此歌曲为没有填词的纯音乐，请您欣赏".into(),
            ..Default::default()
        };
        assert!(q.is_pure_music());
    }

    #[test]
    fn netease_word_timings_in_both_modes() {
        let normalized =
            super::super::normalize::netease_yrc("[1000,1000](1000,500,0)你(1500,500,0)好");
        let l = lyrics(&normalized, "");
        for (mode, expected) in [
            (
                VerbatimMode::Standard,
                "[00:01.000]你[00:01.500]好[00:02.000]",
            ),
            (
                VerbatimMode::A2,
                "[00:01.000]<00:01.000>你<00:01.500>好<00:02.000>",
            ),
        ] {
            let o = RenderOptions {
                kinds: vec![LyricKind::Origin],
                verbatim: mode,
                ..opts()
            };
            assert_eq!(single(render_offline(&l, &o)), expected);
        }
    }

    #[test]
    fn pinyin_keeps_timestamps() {
        let o = RenderOptions {
            kinds: vec![LyricKind::Pinyin],
            ..opts()
        };
        let text = single(render_offline(
            &lyrics("[00:01.000]我们一起唱歌快乐的生活", ""),
            &o,
        ));
        assert!(text.starts_with("[00:01.000]"), "{text}");
        assert!(!text.contains("我们"), "{text}");
        assert!(text.contains("chàng gē"), "{text}");
    }

    #[test]
    fn default_tolerance_pairs_slightly_offset_translations() {
        let l = lyrics(
            "[00:24.388]砂の上に刻んだ言葉\n[00:29.363]君の後ろ姿",
            "[00:24.330]刻写在沙滩上的文字\n[00:29.380]以及你的背影",
        );
        let o = RenderOptions {
            layout: LyricLayout::Merge,
            merge_separator: " / ".into(),
            ..opts()
        };
        assert_eq!(
            single(render_offline(&l, &o)),
            "[00:24.388]砂の上に刻んだ言葉 / 刻写在沙滩上的文字\n[00:29.363]君の後ろ姿 / 以及你的背影"
        );
    }

    #[test]
    fn plain_lyrics_have_no_zero_timestamps() {
        let o = RenderOptions {
            kinds: vec![LyricKind::Origin],
            ..opts()
        };
        assert_eq!(
            single(render_offline(
                &lyrics("Look at the stars\nLook how they shine", ""),
                &o
            )),
            "Look at the stars\nLook how they shine"
        );
        assert_eq!(
            single(render_offline(&lyrics("[00:00.000]纯音乐", ""), &o)),
            "[00:00.000]纯音乐"
        );
    }

    #[test]
    fn a2_conversion() {
        for (input, expected) in [
            (
                "[00:04.260]遠[00:04.940]い[00:05.150]夏",
                "[00:04.260]<00:04.260>遠<00:04.940>い<00:05.150>夏",
            ),
            (
                "[00:04.26]遠[00:04.94]い[00:05.15]夏",
                "[00:04.26]<00:04.26>遠<00:04.94>い<00:05.15>夏",
            ),
            ("[00:10.50]夏", "[00:10.50]<00:10.50>夏"),
            ("[00:10]夏", "[00:10]<00:10>夏"),
            (
                "[00:10]夏[00:15.5]の[00:20.50]日",
                "[00:10]<00:10>夏<00:15.5>の<00:20.50>日",
            ),
            ("", ""),
            ("遠い夏", "遠い夏"),
        ] {
            assert_eq!(to_a2(input), expected);
        }
    }

    struct Upper;

    #[async_trait]
    impl Translator for Upper {
        fn supports(&self, _from: Language, to: Language) -> bool {
            to == Language::English
        }
        async fn translate(
            &self,
            inputs: &[String],
            _f: Language,
            _t: Language,
        ) -> Result<Vec<String>> {
            Ok(inputs.iter().map(|s| format!("EN:{s}")).collect())
        }
    }

    #[tokio::test]
    async fn machine_translation_uses_translator() {
        let o = RenderOptions {
            kinds: vec![LyricKind::Origin, LyricKind::English],
            ..opts()
        };
        let out = render(
            &lyrics("[00:01.000]这是中文歌词\n[00:02.000]第二行歌词", ""),
            &o,
            Some(&Upper),
        )
        .await
        .unwrap();
        assert_eq!(
            single(out),
            "[00:01.000]这是中文歌词\n[00:01.000]EN:这是中文歌词\n[00:02.000]第二行歌词\n[00:02.000]EN:第二行歌词"
        );
    }
}
