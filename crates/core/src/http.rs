//! HTTP client construction from the network settings.

use std::time::Duration;

use crate::error::{Error, Result};
use crate::model::ProxyMode;
use crate::settings::NetworkSettings;

/// Browser-like user agent used by default.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Builds the shared HTTP client: proxy mode, timeout, compression and redirects.
pub fn build_client(net: &NetworkSettings) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(Duration::from_secs(net.timeout_secs.max(1)))
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(10));

    match net.proxy_mode {
        ProxyMode::System => {}
        ProxyMode::Direct => builder = builder.no_proxy(),
        ProxyMode::Http => {
            let host = net.proxy_host.trim();
            if host.is_empty() {
                return Err(Error::Config("the HTTP proxy host is empty".into()));
            }
            let url = if host.contains("://") {
                host.to_owned()
            } else {
                format!("http://{host}:{}", net.proxy_port)
            };
            let mut proxy = reqwest::Proxy::all(&url)
                .map_err(|e| Error::Config(format!("proxy {url}: {e}")))?;
            if !net.proxy_username.is_empty() {
                proxy = proxy.basic_auth(&net.proxy_username, &net.proxy_password);
            }
            builder = builder.proxy(proxy);
        }
    }
    builder
        .build()
        .map_err(|e| Error::Config(format!("HTTP client: {e}")))
}

/// Tests connectivity through the configured proxy (the original requested `c.y.qq.com`).
pub async fn test_connectivity(client: &reqwest::Client) -> Result<u16> {
    let resp = client
        .get("https://c.y.qq.com/")
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    Ok(resp.status().as_u16())
}
