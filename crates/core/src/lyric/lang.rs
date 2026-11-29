//! Language detection of lyric texts (replaces NTextCat in the original).

use whatlang::Lang;

use crate::model::Language;

fn map(lang: Lang) -> Language {
    match lang {
        Lang::Cmn => Language::Chinese,
        Lang::Jpn => Language::Japanese,
        Lang::Kor => Language::Korean,
        Lang::Eng => Language::English,
        Lang::Fra => Language::French,
        Lang::Ita => Language::Italian,
        Lang::Rus => Language::Russian,
        _ => Language::Other,
    }
}

/// Detects the language of one line.
pub fn detect_line(text: &str) -> Option<Language> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    whatlang::detect(text).map(|info| map(info.lang()))
}

/// The most common language of the lines (ties go to the language seen first); `Other` without lines.
pub fn detect_language<'a>(lines: impl IntoIterator<Item = &'a str>) -> Language {
    let mut counts: Vec<(Language, usize)> = Vec::new();
    for line in lines {
        if let Some(lang) = detect_line(line) {
            match counts.iter_mut().find(|(l, _)| *l == lang) {
                Some((_, c)) => *c += 1,
                None => counts.push((lang, 1)),
            }
        }
    }
    let mut best: Option<(Language, usize)> = None;
    for (lang, count) in counts {
        if best.is_none_or(|(_, c)| count > c) {
            best = Some((lang, count));
        }
    }
    best.map_or(Language::Other, |(l, _)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        assert_eq!(
            detect_language(["这是中文歌词", "我们一起唱歌"]),
            Language::Chinese
        );
        assert_eq!(
            detect_language(["こんにちは、元気ですか", "遠い夏の日"]),
            Language::Japanese
        );
        assert_eq!(
            detect_language(["I don't wanna talk about things we've gone through"]),
            Language::English
        );
        assert_eq!(detect_language(std::iter::empty()), Language::Other);
    }
}
