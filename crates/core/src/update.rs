//! Update check against GitHub releases.

use serde::Deserialize;

use crate::error::{Error, Result};

/// `owner/repo` whose releases are checked; empty disables the update check.
pub const UPDATE_REPO: &str = match option_env!("LYRICBRIDGE_UPDATE_REPO") {
    Some(r) => r,
    None => "",
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub notes: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
}

fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-'])
        .map_while(|p| p.parse().ok())
        .collect()
}

/// Whether `latest` is newer than `current` (numeric comparison of dotted versions).
pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

pub fn is_enabled() -> bool {
    !UPDATE_REPO.is_empty()
}

/// The latest release when it is newer than this build.
pub async fn check(http: &reqwest::Client) -> Result<Option<Release>> {
    if !is_enabled() {
        return Err(Error::Unsupported("update check"));
    }
    let url = format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest");
    let r: GhRelease = http
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "lyricbridge")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(is_newer(&r.tag_name, CURRENT_VERSION).then_some(Release {
        version: r.tag_name,
        url: r.html_url,
        notes: r.body,
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::is_newer("v0.2.0", "0.1.9"));
        assert!(!super::is_newer("0.1.0", "0.1.0"));
        assert!(super::is_newer("1.10.0", "1.9.3"));
    }
}
