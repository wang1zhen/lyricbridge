//! Cookie inspection. Port of `CookieInspector` (LoginProbe.cs).

use crate::provider::{AuthKind, LoginStatus};

/// Cleans a pasted cookie: surrounding quotes, a leading `Cookie:` header name and line breaks.
pub fn normalize_cookie(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_owned();
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("cookie:") {
        s = s[7..].trim().to_owned();
    }
    s.split(['\r', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses `a=b; c=d` into pairs (keys keep their case; lookups ignore it).
pub fn parse_cookie(cookie: &str) -> Vec<(String, String)> {
    cookie
        .split(';')
        .filter_map(|part| {
            let (k, v) = part.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_owned(), v.trim().to_owned()))
        })
        .collect()
}

/// Value of a cookie key, ignoring case; empty values count as missing.
pub fn cookie_value<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case(key) && !v.is_empty())
        .map(|(_, v)| v.as_str())
}

/// Offline check of a cookie against the provider's required keys.
pub fn inspect(cookie: Option<&str>, auth: &AuthKind) -> Option<LoginStatus> {
    let AuthKind::Cookie { required_keys } = auth else {
        return Some(LoginStatus::NotApplicable);
    };
    let cookie = cookie.map(normalize_cookie).unwrap_or_default();
    if cookie.is_empty() {
        return Some(LoginStatus::NotConfigured);
    }
    let pairs = parse_cookie(&cookie);
    let ok = required_keys
        .iter()
        .all(|group| group.iter().any(|k| cookie_value(&pairs, k).is_some()));
    if ok {
        None
    } else {
        Some(LoginStatus::Malformed)
    }
}

/// QQ uin from a cookie: `uin`, `wxuin` or `qqmusic_uin`, without the leading `o` and zeros.
pub fn qq_uin(cookie: &str) -> Option<String> {
    let pairs = parse_cookie(&normalize_cookie(cookie));
    ["uin", "wxuin", "qqmusic_uin"].iter().find_map(|k| {
        let v = cookie_value(&pairs, k)?;
        let v = v.trim_start_matches(['o', 'O']).trim_start_matches('0');
        (!v.is_empty()).then(|| v.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const QQ: AuthKind = AuthKind::Cookie {
        required_keys: &[
            &["uin", "wxuin", "qqmusic_uin"],
            &["qm_keyst", "qqmusic_key"],
        ],
    };

    #[test]
    fn normalizes_and_inspects() {
        assert_eq!(normalize_cookie("Cookie: a=1;\r\n b=2"), "a=1; b=2");
        assert_eq!(inspect(None, &QQ), Some(LoginStatus::NotConfigured));
        assert_eq!(
            inspect(Some("uin=o0123"), &QQ),
            Some(LoginStatus::Malformed)
        );
        assert_eq!(inspect(Some("UIN=o0123; qm_keyst=x"), &QQ), None);
        assert_eq!(qq_uin("uin=o00123; qm_keyst=x").as_deref(), Some("123"));
        assert_eq!(
            inspect(Some("x"), &AuthKind::None),
            Some(LoginStatus::NotApplicable)
        );
    }
}
