//! Machine translation APIs (Baidu Translate, Caiyun Xiaoyi) with a per-line cache.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use dashmap::DashMap;
use md5::{Digest, Md5};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::error::{Error, Result};
use crate::lyric::Translator;
use crate::model::Language;
use crate::settings::TranslateSettings;

type CacheKey = (&'static str, Language, Language, String);

/// Translation cache shared by all translators of a process.
#[derive(Default)]
pub struct TranslationCache(DashMap<CacheKey, String>);

/// Picks the configured translator: Caiyun when it has a token, otherwise Baidu (like the original).
pub fn configured_translator(
    http: &reqwest::Client,
    settings: &TranslateSettings,
    cache: Arc<TranslationCache>,
) -> Option<Arc<dyn Translator>> {
    if !settings.caiyun_token.trim().is_empty() {
        return Some(Arc::new(CaiyunTranslator {
            http: http.clone(),
            token: settings.caiyun_token.trim().into(),
            cache,
        }));
    }
    if !settings.baidu_app_id.trim().is_empty() && !settings.baidu_secret.trim().is_empty() {
        return Some(Arc::new(BaiduTranslator {
            http: http.clone(),
            app_id: settings.baidu_app_id.trim().into(),
            secret: settings.baidu_secret.trim().into(),
            last: Mutex::new(None),
            cache,
        }));
    }
    None
}

/// Translates through the cache: only lines not translated before reach `call`.
async fn cached<F, Fut>(
    cache: &TranslationCache,
    api: &'static str,
    inputs: &[String],
    from: Language,
    to: Language,
    call: F,
) -> Result<Vec<String>>
where
    F: FnOnce(Vec<String>) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<String>>>,
{
    let key = |s: &str| (api, from, to, s.to_owned());
    let missing: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        inputs
            .iter()
            .filter(|s| !cache.0.contains_key(&key(s)) && seen.insert((*s).clone()))
            .cloned()
            .collect()
    };
    if !missing.is_empty() {
        let outputs = call(missing.clone()).await?;
        for (i, o) in missing.iter().zip(outputs) {
            cache.0.insert(key(i), o);
        }
    }
    Ok(inputs
        .iter()
        .map(|s| cache.0.get(&key(s)).map(|v| v.clone()).unwrap_or_default())
        .collect())
}

pub struct BaiduTranslator {
    http: reqwest::Client,
    app_id: String,
    secret: String,
    last: Mutex<Option<Instant>>,
    cache: Arc<TranslationCache>,
}

const BAIDU_URL: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";
const BAIDU_CHUNK: usize = 2000;

fn baidu_lang(l: Language) -> &'static str {
    match l {
        Language::English => "en",
        Language::Japanese => "jp",
        Language::Korean => "kor",
        Language::Russian => "ru",
        Language::French => "fra",
        Language::Italian => "it",
        Language::Chinese => "zh",
        Language::Other => "auto",
    }
}

#[derive(Deserialize)]
struct BaiduResp {
    error_code: Option<serde_json::Value>,
    trans_result: Option<Vec<BaiduItem>>,
}

#[derive(Deserialize)]
struct BaiduItem {
    src: String,
    dst: String,
}

impl BaiduTranslator {
    async fn call(&self, inputs: Vec<String>, from: Language, to: Language) -> Result<Vec<String>> {
        // Chunks of about 2000 characters, as the API limits the query length.
        let mut chunks: Vec<Vec<&str>> = Vec::new();
        let mut total = 0;
        for s in &inputs {
            total += s.chars().count();
            let idx = total / BAIDU_CHUNK;
            while chunks.len() < idx + 1 {
                chunks.push(Vec::new());
            }
            chunks[idx].push(s);
        }
        let mut dict: HashMap<String, String> = HashMap::new();
        for chunk in chunks.into_iter().filter(|c| !c.is_empty()) {
            let q = chunk.join("\n");
            let salt = {
                let mut last = self.last.lock().await;
                if let Some(t) = *last {
                    let elapsed = t.elapsed();
                    if elapsed < Duration::from_secs(1) {
                        tokio::time::sleep(Duration::from_secs(1) - elapsed).await;
                    }
                }
                *last = Some(Instant::now());
                rand::random::<u32>() % 1000
            };
            let sign = format!(
                "{:x}",
                Md5::digest(format!("{}{}{}{}", self.app_id, q, salt, self.secret))
            );
            let resp: BaiduResp = self
                .http
                .get(BAIDU_URL)
                .query(&[
                    ("q", q.as_str()),
                    ("from", baidu_lang(from)),
                    ("to", baidu_lang(to)),
                    ("appid", &self.app_id),
                    ("salt", &salt.to_string()),
                    ("sign", &sign),
                ])
                .send()
                .await?
                .json()
                .await?;
            if let Some(code) = resp
                .error_code
                .as_ref()
                .map(|c| c.to_string().trim_matches('"').to_owned())
                && !code.is_empty()
                && code != "52000"
            {
                return Err(Error::TranslateAuth(format!(
                    "Baidu error {code} -> https://fanyi-api.baidu.com/doc/21"
                )));
            }
            let items = resp
                .trans_result
                .ok_or_else(|| Error::TranslateAuth("Baidu".into()))?;
            for it in items {
                dict.insert(it.src, it.dst);
            }
        }
        Ok(inputs
            .iter()
            .map(|s| dict.get(s).cloned().unwrap_or_default())
            .collect())
    }
}

#[async_trait]
impl Translator for BaiduTranslator {
    fn supports(&self, _from: Language, _to: Language) -> bool {
        true
    }

    async fn translate(
        &self,
        inputs: &[String],
        from: Language,
        to: Language,
    ) -> Result<Vec<String>> {
        cached(&self.cache, "baidu", inputs, from, to, |missing| {
            self.call(missing, from, to)
        })
        .await
    }
}

pub struct CaiyunTranslator {
    http: reqwest::Client,
    token: String,
    cache: Arc<TranslationCache>,
}

const CAIYUN_URL: &str = "http://api.interpreter.caiyunai.com/v1/translator";

fn caiyun_lang(l: Language) -> &'static str {
    match l {
        Language::Chinese => "zh",
        Language::English => "en",
        Language::Japanese => "ja",
        _ => "auto",
    }
}

#[derive(Deserialize)]
struct CaiyunResp {
    target: Option<Vec<String>>,
}

impl CaiyunTranslator {
    async fn call(&self, inputs: Vec<String>, from: Language, to: Language) -> Result<Vec<String>> {
        let mut out = Vec::with_capacity(inputs.len());
        for chunk in inputs.chunks(15) {
            let body = serde_json::json!({
                "source": chunk,
                "trans_type": format!("{}2{}", caiyun_lang(from), caiyun_lang(to)),
                "request_id": "demo",
                "detect": true,
            });
            let resp: CaiyunResp = self
                .http
                .post(CAIYUN_URL)
                .header("x-authorization", format!("token {}", self.token))
                .json(&body)
                .send()
                .await?
                .json()
                .await?;
            match resp.target {
                Some(t) if t.len() == chunk.len() => out.extend(t),
                _ => return Err(Error::TranslateAuth("Caiyun".into())),
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl Translator for CaiyunTranslator {
    fn supports(&self, from: Language, to: Language) -> bool {
        matches!(
            (from, to),
            (Language::Chinese, Language::English | Language::Japanese)
                | (Language::English, Language::Chinese)
                | (Language::Japanese, Language::Chinese)
        )
    }

    async fn translate(
        &self,
        inputs: &[String],
        from: Language,
        to: Language,
    ) -> Result<Vec<String>> {
        cached(&self.cache, "caiyun", inputs, from, to, |missing| {
            self.call(missing, from, to)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caiyun_support_table() {
        let t = CaiyunTranslator {
            http: reqwest::Client::new(),
            token: "x".into(),
            cache: Default::default(),
        };
        assert!(t.supports(Language::Chinese, Language::English));
        assert!(t.supports(Language::Chinese, Language::Japanese));
        assert!(t.supports(Language::English, Language::Chinese));
        assert!(t.supports(Language::Japanese, Language::Chinese));
        assert!(!t.supports(Language::English, Language::Japanese));
        assert!(!t.supports(Language::Korean, Language::Chinese));
    }

    #[tokio::test]
    async fn cache_only_calls_for_missing_lines() {
        let cache = TranslationCache::default();
        let inputs = vec!["a".to_string(), "b".to_string(), "a".to_string()];
        let out = cached(
            &cache,
            "t",
            &inputs,
            Language::English,
            Language::Chinese,
            |m| async move {
                assert_eq!(m, vec!["a", "b"]);
                Ok(m.iter().map(|s| s.to_uppercase()).collect())
            },
        )
        .await
        .unwrap();
        assert_eq!(out, vec!["A", "B", "A"]);
        let out = cached(
            &cache,
            "t",
            &inputs,
            Language::English,
            Language::Chinese,
            |_m| async move { panic!("everything is cached") },
        )
        .await
        .unwrap();
        assert_eq!(out, vec!["A", "B", "A"]);
    }
}
