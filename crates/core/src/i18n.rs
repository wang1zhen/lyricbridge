//! Localization: flat `key → text` JSON files (reused from the original application).

use std::collections::HashMap;
use std::sync::LazyLock;

use parking_lot::RwLock;

pub const LANGUAGES: &[(&str, &str)] = &[
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en-US", "English"),
];

const ZH_CN: &str = include_str!("../../../assets/locales/zh-CN.json");
const ZH_TW: &str = include_str!("../../../assets/locales/zh-TW.json");
const EN_US: &str = include_str!("../../../assets/locales/en-US.json");
/// Keys added by LyricBridge, per language.
const EXTRA: &str = include_str!("../../../assets/locales/extra.json");

type Table = HashMap<String, String>;

static TABLES: LazyLock<HashMap<&'static str, Table>> = LazyLock::new(|| {
    let parse = |s: &str| {
        serde_json::from_str::<Table>(s.trim_start_matches('\u{feff}')).unwrap_or_default()
    };
    let mut tables = HashMap::from([
        ("zh-CN", parse(ZH_CN)),
        ("zh-TW", parse(ZH_TW)),
        ("en-US", parse(EN_US)),
    ]);
    let extra: HashMap<String, Table> = serde_json::from_str(EXTRA).unwrap_or_default();
    for (lang, table) in tables.iter_mut() {
        if let Some(e) = extra.get(*lang) {
            table.extend(e.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    tables
});

static CURRENT: LazyLock<RwLock<&'static str>> = LazyLock::new(|| RwLock::new("zh-CN"));

/// Maps any language tag to a supported one (unknown → zh-CN).
pub fn normalize_language(lang: &str) -> &'static str {
    let l = lang.replace('_', "-").to_lowercase();
    if l.starts_with("zh-tw")
        || l.starts_with("zh-hk")
        || l.starts_with("zh-hant")
        || l.starts_with("zh-mo")
    {
        "zh-TW"
    } else if l.starts_with("en") {
        "en-US"
    } else {
        "zh-CN"
    }
}

pub fn set_language(lang: &str) {
    *CURRENT.write() = normalize_language(lang);
}

pub fn language() -> &'static str {
    *CURRENT.read()
}

/// Text of `key` in the current language, then zh-CN, then the key itself.
pub fn t(key: &str) -> String {
    let lang = language();
    TABLES
        .get(lang)
        .and_then(|t| t.get(key))
        .or_else(|| TABLES.get("zh-CN").and_then(|t| t.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}

/// [`t`] with `{0}`, `{1}`… replaced by `args`.
pub fn tf(key: &str, args: &[&str]) -> String {
    let mut s = t(key);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), a);
    }
    s
}

/// [`t`] with `{name}` placeholders replaced.
pub fn tn(key: &str, args: &[(&str, &str)]) -> String {
    let mut s = t(key);
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// Localized message of an error.
pub fn error_message(e: &crate::Error) -> String {
    let args = e.i18n_args();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let msg = tf(e.i18n_key(), &refs);
    match e {
        crate::Error::Network(d)
        | crate::Error::Api(d)
        | crate::Error::Other(d)
        | crate::Error::Config(d) => {
            format!("{msg} ({d})")
        }
        crate::Error::Io(io) => format!("{msg} ({io})"),
        _ => msg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups_fall_back() {
        assert_eq!(normalize_language("zh_TW"), "zh-TW");
        assert_eq!(normalize_language("fr"), "zh-CN");
        assert!(TABLES["en-US"].len() > 400);
        assert_eq!(t("No.Such.Key"), "No.Such.Key");
        // Every zh-CN key exists in the other languages.
        for lang in ["zh-TW", "en-US"] {
            for k in TABLES["zh-CN"].keys() {
                assert!(TABLES[lang].contains_key(k), "{lang} misses {k}");
            }
        }
    }
}
