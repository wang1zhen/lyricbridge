use std::sync::Arc;
use std::time::Duration;

use super::link::Resolution;
use super::{
    DynProvider, InputTarget, MusicProvider, ProviderDescriptor, ProviderId, resolve_input_offline,
};
use crate::error::{Error, Result};
use crate::model::SearchKind;

/// The registered providers, in display order.
#[derive(Clone, Default)]
pub struct ProviderRegistry {
    providers: Vec<DynProvider>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, provider: impl MusicProvider) -> &mut Self {
        self.register_arc(Arc::new(provider))
    }

    pub fn register_arc(&mut self, provider: DynProvider) -> &mut Self {
        self.providers.retain(|p| p.id() != provider.id());
        self.providers.push(provider);
        self
    }

    pub fn all(&self) -> &[DynProvider] {
        &self.providers
    }

    pub fn ids(&self) -> impl Iterator<Item = &ProviderId> {
        self.providers.iter().map(|p| p.id())
    }

    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.providers.iter().map(|p| p.descriptor())
    }

    pub fn get(&self, id: &ProviderId) -> Option<&DynProvider> {
        self.providers.iter().find(|p| p.id() == id)
    }

    pub fn require(&self, id: &ProviderId) -> Result<&DynProvider> {
        self.get(id)
            .ok_or_else(|| Error::Config(format!("unknown provider `{id}`")))
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// Resolves an id or link, following short links over the network.
    pub async fn resolve_input(
        &self,
        http: &reqwest::Client,
        input: &str,
        provider: &ProviderId,
        kind: SearchKind,
    ) -> Result<InputTarget> {
        let mut current = input.trim().to_owned();
        let mut provider = provider.clone();
        let mut kind = kind;
        for _ in 0..3 {
            match resolve_input_offline(&self.providers, &current, &provider, kind)? {
                Resolution::Target(mut target) => {
                    target.query = input.trim().to_owned();
                    return Ok(target);
                }
                Resolution::ShortLink {
                    provider: p,
                    kind: k,
                    url,
                } => {
                    let final_url = follow_short_link(http, &url).await?;
                    let provider_impl = self.require(&p)?;
                    match final_url {
                        Some(u) if provider_impl.short_link(&u).is_none() => {
                            current = u;
                            provider = p;
                            kind = k;
                        }
                        _ => return Err(Error::InputIdIllegal(input.to_owned())),
                    }
                }
            }
        }
        Err(Error::InputIdIllegal(input.to_owned()))
    }
}

/// Requests a share short link and returns the address it ends at, or `None` for an error page.
async fn follow_short_link(http: &reqwest::Client, url: &str) -> Result<Option<String>> {
    if reqwest::Url::parse(url).is_err() {
        return Err(Error::InputIdIllegal(url.to_owned()));
    }
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| Error::ShortLinkUnreachable(e.to_string()))?;
    if resp.status().is_success() {
        Ok(Some(resp.url().to_string()))
    } else {
        Ok(None)
    }
}
