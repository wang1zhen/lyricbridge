//! Turning user input (an id or a link) into a provider, a kind and an id. Port of `GlobalUtils.CheckInputId`.

use crate::error::{Error, Result};
use crate::model::SearchKind;
use crate::provider::{DynProvider, ProviderId};

/// A resolved input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTarget {
    /// The text the user typed for this item.
    pub query: String,
    pub provider: ProviderId,
    pub kind: SearchKind,
    pub id: String,
}

/// Outcome of the offline part of input resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Target(InputTarget),
    /// The input is a short link; request `url` and resolve the address it redirects to.
    ShortLink {
        provider: ProviderId,
        kind: SearchKind,
        url: String,
    },
}

/// Resolves `input` without network access.
///
/// * A link picks its provider by host and its kind by keyword (the last match wins, like the original).
/// * A bare id must match the provider's [`IdRule`](crate::provider::IdRule).
/// * Short links come back as [`Resolution::ShortLink`] for the caller to follow.
pub fn resolve_input_offline(
    providers: &[DynProvider],
    input: &str,
    provider: &ProviderId,
    kind: SearchKind,
) -> Result<Resolution> {
    let input = input.trim();
    if input.is_empty() {
        return Err(Error::InputIdIllegal(String::new()));
    }

    let mut provider_id = provider.clone();
    for p in providers {
        if input.contains(p.descriptor().link.host) {
            provider_id = p.id().clone();
        }
    }
    let p = providers
        .iter()
        .find(|p| *p.id() == provider_id)
        .ok_or_else(|| Error::Config(format!("unknown provider `{provider_id}`")))?;
    let desc = p.descriptor();

    let rewritten = p.rewrite_share_link(input);
    let mut kind = kind;
    for (k, keyword) in desc.link.keywords {
        if rewritten.contains(keyword) {
            kind = *k;
        }
    }

    let target = |id: String| {
        Ok(Resolution::Target(InputTarget {
            query: input.to_owned(),
            provider: provider_id.clone(),
            kind,
            id,
        }))
    };

    if desc.link.id_rule.accepts(&rewritten) {
        return target(rewritten);
    }

    if let Some(keyword) = desc.link.keyword(kind)
        && let Some(index) = rewritten.find(keyword)
    {
        let extracted: String = rewritten[index + keyword.len()..]
            .chars()
            .take_while(|c| {
                if desc.link.id_rule == crate::provider::IdRule::Token {
                    crate::provider::IdRule::token_char(*c)
                } else {
                    c.is_alphanumeric()
                }
            })
            .collect();
        let numeric_only = desc.link.id_rule == crate::provider::IdRule::Numeric;
        if extracted.is_empty() || (numeric_only && !extracted.chars().all(char::is_numeric)) {
            return Err(Error::InputIdIllegal(input.to_owned()));
        }
        return target(extracted);
    }

    if let Some(url) = p.short_link(&rewritten) {
        return Ok(Resolution::ShortLink {
            provider: provider_id,
            kind,
            url,
        });
    }

    Err(Error::InputIdIllegal(input.to_owned()))
}
