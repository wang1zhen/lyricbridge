//! QQ Music QRC decryption: a non-standard triple DES (byte order and two S-box entries differ from the
//! standard) followed by zlib. Bit-for-bit port of `Decrypter` / `DESHelper` (QQMusicearchUtils.cs).

use std::io::Read;

const QQ_KEY: &[u8; 24] = b"!@#)(*$%123ZXC!@!@#)(NHL";
const ENCRYPT: bool = true;
const DECRYPT: bool = false;

#[inline]
fn bitnum(a: &[u8], b: usize, c: u32) -> u32 {
    (((a[b / 32 * 4 + 3 - b % 32 / 8] >> (7 - (b % 8))) & 0x01) as u32) << c
}

#[inline]
fn bitnumintr(a: u32, b: u32, c: u32) -> u8 {
    (((a >> (31 - b)) & 0x0000_0001) << c) as u8
}

#[inline]
fn bitnumintl(a: u32, b: u32, c: u32) -> u32 {
    ((a << b) & 0x8000_0000) >> c
}

#[inline]
fn sboxbit(a: u8) -> usize {
    ((a & 0x20) | ((a & 0x1f) >> 1) | ((a & 0x01) << 4)) as usize
}

const SBOX1: [u8; 64] = [
    14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11,
    9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5,
    11, 3, 14, 10, 0, 6, 13,
];
const SBOX2: [u8; 64] = [
    15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 15, 12, 0, 1, 10,
    6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2,
    11, 6, 7, 12, 0, 5, 14, 9,
];
const SBOX3: [u8; 64] = [
    10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14,
    12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7,
    4, 15, 14, 3, 11, 5, 2, 12,
];
const SBOX4: [u8; 64] = [
    7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12,
    1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 10, 13, 8,
    9, 4, 5, 11, 12, 7, 2, 14,
];
const SBOX5: [u8; 64] = [
    2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10,
    3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13,
    6, 15, 0, 9, 10, 4, 5, 3,
];
const SBOX6: [u8; 64] = [
    12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14,
    0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10,
    11, 14, 1, 7, 6, 0, 8, 13,
];
const SBOX7: [u8; 64] = [
    4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12,
    2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7,
    9, 5, 0, 15, 14, 2, 3, 12,
];
const SBOX8: [u8; 64] = [
    13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11,
    0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13,
    15, 12, 9, 0, 3, 5, 6, 11,
];

type Schedule = [[u8; 6]; 16];

fn key_schedule(key: &[u8], mode: bool) -> Schedule {
    const SHIFT: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
    const PERM_C: [usize; 28] = [
        56, 48, 40, 32, 24, 16, 8, 0, 57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2,
        59, 51, 43, 35,
    ];
    const PERM_D: [usize; 28] = [
        62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 60, 52, 44, 36, 28, 20, 12,
        4, 27, 19, 11, 3,
    ];
    const COMPRESSION: [u32; 48] = [
        13, 16, 10, 23, 0, 4, 2, 27, 14, 5, 20, 9, 22, 18, 11, 3, 25, 7, 15, 6, 26, 19, 12, 1, 40,
        51, 30, 36, 46, 54, 29, 39, 50, 44, 32, 47, 43, 48, 38, 55, 33, 52, 45, 41, 49, 35, 28, 31,
    ];
    let mut schedule = [[0u8; 6]; 16];
    let (mut c, mut d) = (0u32, 0u32);
    for i in 0..28 {
        c |= bitnum(key, PERM_C[i], 31 - i as u32);
        d |= bitnum(key, PERM_D[i], 31 - i as u32);
    }
    #[allow(clippy::needless_range_loop)] // kept index-based to mirror the reference implementation
    for i in 0..16 {
        c = ((c << SHIFT[i]) | (c >> (28 - SHIFT[i]))) & 0xffff_fff0;
        d = ((d << SHIFT[i]) | (d >> (28 - SHIFT[i]))) & 0xffff_fff0;
        let to_gen = if mode == DECRYPT { 15 - i } else { i };
        schedule[to_gen] = [0; 6];
        for j in 0..24 {
            schedule[to_gen][j / 8] |= bitnumintr(c, COMPRESSION[j], 7 - (j % 8) as u32);
        }
        for j in 24..48 {
            schedule[to_gen][j / 8] |= bitnumintr(d, COMPRESSION[j] - 27, 7 - (j % 8) as u32);
        }
    }
    schedule
}

fn ip(input: &[u8]) -> [u32; 2] {
    const P0: [usize; 32] = [
        57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37, 29, 21, 13, 5,
        63, 55, 47, 39, 31, 23, 15, 7,
    ];
    const P1: [usize; 32] = [
        56, 48, 40, 32, 24, 16, 8, 0, 58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4,
        62, 54, 46, 38, 30, 22, 14, 6,
    ];
    let mut s = [0u32; 2];
    for (i, (&a, &b)) in P0.iter().zip(P1.iter()).enumerate() {
        s[0] |= bitnum(input, a, 31 - i as u32);
        s[1] |= bitnum(input, b, 31 - i as u32);
    }
    s
}

fn inv_ip(state: [u32; 2]) -> [u8; 8] {
    let mut out = [0u8; 8];
    // Byte k of the output collects bits (base + 8n) of both halves, starting at the order of the original.
    let order: [(usize, u32); 8] = [
        (3, 7),
        (2, 6),
        (1, 5),
        (0, 4),
        (7, 3),
        (6, 2),
        (5, 1),
        (4, 0),
    ];
    for (idx, base) in order {
        out[idx] = bitnumintr(state[1], base, 7)
            | bitnumintr(state[0], base, 6)
            | bitnumintr(state[1], base + 8, 5)
            | bitnumintr(state[0], base + 8, 4)
            | bitnumintr(state[1], base + 16, 3)
            | bitnumintr(state[0], base + 16, 2)
            | bitnumintr(state[1], base + 24, 1)
            | bitnumintr(state[0], base + 24, 0);
    }
    out
}

fn f(state: u32, key: &[u8; 6]) -> u32 {
    let t1 = bitnumintl(state, 31, 0)
        | ((state & 0xf000_0000) >> 1)
        | bitnumintl(state, 4, 5)
        | bitnumintl(state, 3, 6)
        | ((state & 0x0f00_0000) >> 3)
        | bitnumintl(state, 8, 11)
        | bitnumintl(state, 7, 12)
        | ((state & 0x00f0_0000) >> 5)
        | bitnumintl(state, 12, 17)
        | bitnumintl(state, 11, 18)
        | ((state & 0x000f_0000) >> 7)
        | bitnumintl(state, 16, 23);
    let t2 = bitnumintl(state, 15, 0)
        | ((state & 0x0000_f000) << 15)
        | bitnumintl(state, 20, 5)
        | bitnumintl(state, 19, 6)
        | ((state & 0x0000_0f00) << 13)
        | bitnumintl(state, 24, 11)
        | bitnumintl(state, 23, 12)
        | ((state & 0x0000_00f0) << 11)
        | bitnumintl(state, 28, 17)
        | bitnumintl(state, 27, 18)
        | ((state & 0x0000_000f) << 9)
        | bitnumintl(state, 0, 23);
    let mut l = [
        (t1 >> 24) as u8,
        (t1 >> 16) as u8,
        (t1 >> 8) as u8,
        (t2 >> 24) as u8,
        (t2 >> 16) as u8,
        (t2 >> 8) as u8,
    ];
    for i in 0..6 {
        l[i] ^= key[i];
    }
    let s = ((SBOX1[sboxbit(l[0] >> 2)] as u32) << 28)
        | ((SBOX2[sboxbit(((l[0] & 0x03) << 4) | (l[1] >> 4))] as u32) << 24)
        | ((SBOX3[sboxbit(((l[1] & 0x0f) << 2) | (l[2] >> 6))] as u32) << 20)
        | ((SBOX4[sboxbit(l[2] & 0x3f)] as u32) << 16)
        | ((SBOX5[sboxbit(l[3] >> 2)] as u32) << 12)
        | ((SBOX6[sboxbit(((l[3] & 0x03) << 4) | (l[4] >> 4))] as u32) << 8)
        | ((SBOX7[sboxbit(((l[4] & 0x0f) << 2) | (l[5] >> 6))] as u32) << 4)
        | (SBOX8[sboxbit(l[5] & 0x3f)] as u32);
    const P: [u32; 32] = [
        15, 6, 19, 20, 28, 11, 27, 16, 0, 14, 22, 25, 4, 17, 30, 9, 1, 7, 23, 13, 31, 26, 2, 8, 18,
        12, 29, 5, 21, 10, 3, 24,
    ];
    P.iter()
        .enumerate()
        .fold(0, |acc, (i, &b)| acc | bitnumintl(s, b, i as u32))
}

fn crypt(input: &[u8], key: &Schedule) -> [u8; 8] {
    let mut s = ip(input);
    for k in key.iter().take(15) {
        let t = s[1];
        s[1] = f(s[1], k) ^ s[0];
        s[0] = t;
    }
    s[0] ^= f(s[1], &key[15]);
    inv_ip(s)
}

fn triple_des_schedule(mode: bool) -> [Schedule; 3] {
    if mode == ENCRYPT {
        [
            key_schedule(&QQ_KEY[0..], mode),
            key_schedule(&QQ_KEY[8..], DECRYPT),
            key_schedule(&QQ_KEY[16..], mode),
        ]
    } else {
        [
            key_schedule(&QQ_KEY[16..], mode),
            key_schedule(&QQ_KEY[8..], ENCRYPT),
            key_schedule(&QQ_KEY[0..], mode),
        ]
    }
}

fn triple_des(block: &[u8], schedule: &[Schedule; 3]) -> [u8; 8] {
    let a = crypt(block, &schedule[0]);
    let b = crypt(&a, &schedule[1]);
    crypt(&b, &schedule[2])
}

pub fn is_hex(s: &str) -> bool {
    !s.trim().is_empty() && s.len().is_multiple_of(2) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Decrypts a hex QRC payload into text.
pub fn decrypt(hex: &str) -> Option<String> {
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let schedule = triple_des_schedule(DECRYPT);
    let mut data = Vec::with_capacity(bytes.len());
    for chunk in bytes.chunks(8) {
        let mut block = [0u8; 8];
        block[..chunk.len()].copy_from_slice(chunk);
        data.extend_from_slice(&triple_des(&block, &schedule));
    }
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(&data[..])
        .read_to_end(&mut out)
        .ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Inverse of [`decrypt`], used by tests and fixtures.
pub fn encrypt(text: &str) -> String {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(text.as_bytes()).unwrap();
    let mut data = z.finish().unwrap();
    while data.len() % 8 != 0 {
        data.push(0);
    }
    let schedule = triple_des_schedule(ENCRYPT);
    data.chunks(8)
        .flat_map(|c| triple_des(c, &schedule))
        .map(|b| format!("{b:02X}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_round_trip() {
        let dec = triple_des_schedule(DECRYPT);
        let enc = triple_des_schedule(ENCRYPT);
        let block = *b"QRC test";
        assert_eq!(triple_des(&triple_des(&block, &enc), &dec), block);
    }

    #[test]
    fn qrc_round_trip() {
        let qrc = "[1000,1000]你(1000,500)好(1500,500)";
        let hex = encrypt(qrc);
        assert!(is_hex(&hex));
        assert_eq!(decrypt(&hex).as_deref(), Some(qrc));
    }
}
