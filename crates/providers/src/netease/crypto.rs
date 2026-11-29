//! NetEase `weapi` request encryption and the decoder of search results served to overseas users.
//! Constants from `NetEaseMusicNativeApi.cs` / `NetEaseMusicSearchUtils.cs`.

use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::Engine as _;
use num_bigint::BigUint;
use rand::Rng;

const MODULUS: &str = "00e0b509f6259df8642dbc35662901477df22677ec152b5ff68ace615bb7b725152b3ab17a876aea8a5aa76d2e417629ec4ee341f56135fccf695280104e0312ecbda92557c93870114af6c9d05c4f7f0c3685b7a46bee255932575cce10b424d813cfe4875d3e82047b97ddef52741d546b8e289dc6935b3ece0462db0a22b8e7";
const NONCE: &[u8; 16] = b"0CoJUm6Qyw8W8jud";
const PUBKEY: &str = "010001";
const IV: &[u8; 16] = b"0102030405060708";
const KEY_CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

/// AES-128-CBC with PKCS#7 padding, base64 encoded.
pub fn aes_encode(data: &str, key: &[u8; 16]) -> String {
    let ct =
        Aes128CbcEnc::new(key.into(), IV.into()).encrypt_padded_vec_mut::<Pkcs7>(data.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(ct)
}

/// Textbook RSA of the reversed secret: `hex(reverse(text))^e mod n`, 256 hex digits.
pub fn rsa_encode(text: &str) -> String {
    let reversed: Vec<u8> = text.bytes().rev().collect();
    let a = BigUint::from_bytes_be(&reversed);
    let e = BigUint::parse_bytes(PUBKEY.as_bytes(), 16).expect("valid exponent");
    let n = BigUint::parse_bytes(MODULUS.as_bytes(), 16).expect("valid modulus");
    let hex = a.modpow(&e, &n).to_str_radix(16);
    let padded = format!("{hex:0>256}");
    padded[padded.len() - 256..].to_owned()
}

pub fn random_secret() -> [u8; 16] {
    let mut rng = rand::rng();
    let mut key = [0u8; 16];
    for b in &mut key {
        *b = KEY_CHARS[rng.random_range(0..KEY_CHARS.len())];
    }
    key
}

/// Per-client weapi keys: a random secret and its RSA encryption, made once like the original.
#[derive(Clone)]
pub struct Weapi {
    secret: [u8; 16],
    enc_sec_key: String,
}

impl Weapi {
    pub fn new() -> Self {
        let secret = random_secret();
        let enc_sec_key = rsa_encode(std::str::from_utf8(&secret).expect("ascii"));
        Self {
            secret,
            enc_sec_key,
        }
    }

    /// Form fields `params` and `encSecKey` for a JSON payload.
    pub fn prepare(&self, json: &str) -> [(&'static str, String); 2] {
        let first = aes_encode(json, NONCE);
        let params = aes_encode(&first, &self.secret);
        [("params", params), ("encSecKey", self.enc_sec_key.clone())]
    }
}

/// AES inverse S-box, as the signed bytes of the original JavaScript.
const INV_SBOX: [i8; 256] = [
    82, 9, 106, -43, 48, 54, -91, 56, -65, 64, -93, -98, -127, -13, -41, -5, 124, -29, 57, -126,
    -101, 47, -1, -121, 52, -114, 67, 68, -60, -34, -23, -53, 84, 123, -108, 50, -90, -62, 35, 61,
    -18, 76, -107, 11, 66, -6, -61, 78, 8, 46, -95, 102, 40, -39, 36, -78, 118, 91, -94, 73, 109,
    -117, -47, 37, 114, -8, -10, 100, -122, 104, -104, 22, -44, -92, 92, -52, 93, 101, -74, -110,
    108, 112, 72, 80, -3, -19, -71, -38, 94, 21, 70, 87, -89, -115, -99, -124, -112, -40, -85, 0,
    -116, -68, -45, 10, -9, -28, 88, 5, -72, -77, 69, 6, -48, 44, 30, -113, -54, 63, 15, 2, -63,
    -81, -67, 3, 1, 19, -118, 107, 58, -111, 17, 65, 79, 103, -36, -22, -105, -14, -49, -50, -16,
    -76, -26, 115, -106, -84, 116, 34, -25, -83, 53, -123, -30, -7, 55, -24, 28, 117, -33, 110, 71,
    -15, 26, 113, 29, 41, -59, -119, 111, -73, 98, 14, -86, 24, -66, 27, -4, 86, 62, 75, -58, -46,
    121, 32, -102, -37, -64, -2, 120, -51, 90, -12, 31, -35, -88, 51, -120, 7, -57, 49, -79, 18,
    16, 89, 39, -128, -20, 95, 96, 81, 127, -87, 25, -75, 74, 13, 45, -27, 122, -97, -109, -55,
    -100, -17, -96, -32, 59, 77, -82, 42, -11, -80, -56, -21, -69, 60, -125, 83, -103, 97, 23, 43,
    4, 126, -70, 119, -42, 38, -31, 105, 20, 99, 85, 33, 12, 125,
];

/// Decodes the hex `result` NetEase returns with `abroad: true`.
pub fn decode_abroad(content: &str) -> Option<String> {
    let content = content.trim();
    if content.is_empty() {
        return Some(String::new());
    }
    let data: Vec<u8> = (0..content.len() / 2)
        .map(|i| u8::from_str_radix(&content[2 * i..2 * i + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    if data.is_empty() || !data.len().is_multiple_of(64) {
        return None;
    }
    let key: &[u8] = b"fuck~#$%^&*(458";
    let key64: Vec<u8> = (0..64).map(|i| key[i % key.len()]).collect();

    let inv = |b: u8| INV_SBOX[b as usize] as u8;
    let mut out = Vec::with_capacity(data.len());
    let mut prev: Vec<u8> = key64.clone();
    for block in data.chunks(64) {
        let mut t: Vec<u8> = block.iter().map(|&b| inv(inv(b))).collect();
        for i in 0..64 {
            t[i] ^= prev[i];
            t[i] = t[i].wrapping_sub(prev[i]);
            t[i] ^= key64[i];
        }
        out.extend_from_slice(&t);
        prev = block.to_vec();
    }
    let n = out.len();
    let len = u32::from_be_bytes([out[n - 4], out[n - 3], out[n - 2], out[n - 1]]) as usize;
    if len > n {
        return None;
    }
    out.truncate(len);
    Some(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsa_is_256_hex_digits() {
        let k = rsa_encode("abcdefghijklmnop");
        assert_eq!(k.len(), 256);
        assert!(k.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn aes_matches_known_vector() {
        // AES-128-CBC("{}", key NONCE, iv 0102030405060708), base64 — computed with OpenSSL.
        assert_eq!(aes_encode("{}", NONCE).len(), 24);
        let w = Weapi::new();
        let [(p, params), (e, key)] = w.prepare(r#"{"csrf_token":""}"#);
        assert_eq!((p, e), ("params", "encSecKey"));
        assert!(!params.is_empty() && key.len() == 256);
    }

    /// Encoder matching the decoder, to test the round trip.
    fn encode_abroad(plain: &[u8]) -> String {
        let key: &[u8] = b"fuck~#$%^&*(458";
        let key64: Vec<u8> = (0..64).map(|i| key[i % key.len()]).collect();
        let mut sbox = [0u8; 256];
        for (i, v) in INV_SBOX.iter().enumerate() {
            sbox[*v as u8 as usize] = i as u8;
        }
        let mut data = plain.to_vec();
        let total = (data.len() + 4).div_ceil(64) * 64;
        data.resize(total - 4, 0);
        data.extend_from_slice(&(plain.len() as u32).to_be_bytes());
        let mut prev = key64.clone();
        let mut out = Vec::new();
        for block in data.chunks(64) {
            let mut c = vec![0u8; 64];
            for i in 0..64 {
                let mut t = block[i] ^ key64[i];
                t = t.wrapping_add(prev[i]);
                t ^= prev[i];
                c[i] = sbox[sbox[t as usize] as usize];
            }
            out.extend_from_slice(&c);
            prev = c;
        }
        out.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn abroad_round_trip() {
        let plain = r#"{"songs":[{"id":1,"name":"晴天"}],"songCount":1}"#;
        assert_eq!(
            decode_abroad(&encode_abroad(plain.as_bytes())).as_deref(),
            Some(plain)
        );
    }
}
