//! Helpers shared by the providers: lenient JSON access and request building.

use lyricbridge_core::{Error, Result};
use serde_json::Value;

/// Case-insensitive, type-lenient access to JSON (the original used Newtonsoft, which matches property names
/// case-insensitively and converts numbers to strings).
pub trait Json {
    fn get_ci(&self, key: &str) -> Option<&Value>;
    /// String value (numbers are converted); empty when missing.
    fn s(&self, key: &str) -> String;
    /// Integer value (numeric strings are parsed); 0 when missing.
    fn i(&self, key: &str) -> i64;
    fn b(&self, key: &str) -> bool;
    fn arr(&self, key: &str) -> &[Value];
    fn o(&self, key: &str) -> &Value;
}

static NULL: Value = Value::Null;

impl Json for Value {
    fn get_ci(&self, key: &str) -> Option<&Value> {
        let obj = self.as_object()?;
        obj.get(key).or_else(|| {
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
        })
    }

    fn s(&self, key: &str) -> String {
        match self.get_ci(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        }
    }

    fn i(&self, key: &str) -> i64 {
        match self.get_ci(key) {
            Some(Value::Number(n)) => n
                .as_i64()
                .or_else(|| n.as_f64().map(|f| f as i64))
                .unwrap_or(0),
            Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
            _ => 0,
        }
    }

    fn b(&self, key: &str) -> bool {
        match self.get_ci(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => false,
        }
    }

    fn arr(&self, key: &str) -> &[Value] {
        self.get_ci(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn o(&self, key: &str) -> &Value {
        self.get_ci(key).unwrap_or(&NULL)
    }
}

/// Names of a JSON array of `{ "name": … }` objects.
pub fn names(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .map(|v| v.s("name"))
        .filter(|n| !n.trim().is_empty())
        .collect()
}

/// Parses a response body as JSON.
pub fn parse_json(text: &str) -> Result<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| Error::api(format!("invalid JSON: {e}")))
}

/// `yyyy-MM-dd` of a Unix time in milliseconds, in China time (UTC+8) like the original.
pub fn date_from_ms(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp_millis(ms + 8 * 3600 * 1000)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Reads the body of a successful response as text.
pub async fn text(resp: reqwest::Response) -> Result<String> {
    let resp = resp.error_for_status()?;
    Ok(resp.text().await?)
}

/// Random digits.
pub fn random_digits(n: usize) -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    (0..n)
        .map(|_| char::from(b'0' + rng.random_range(0..10u8)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_json() {
        let v: Value =
            serde_json::from_str(r#"{"Req_1":{"code":"2001"},"id":123,"name":"x"}"#).unwrap();
        assert_eq!(v.o("req_1").i("CODE"), 2001);
        assert_eq!(v.s("ID"), "123");
        assert_eq!(v.o("missing").s("x"), "");
        assert_eq!(date_from_ms(1_059_580_800_000), "2003-07-31");
    }
}
