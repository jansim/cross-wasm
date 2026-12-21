//! ESP32-S3 SHA accelerator (typical "SHA" block at 0x6003_B000), register-driven mode.
//!
//! Software writes one message block to SHA_M_MEM, then START (first block, initial hash)
//! or CONTINUE (chain from SHA_H_MEM). Registers hold the byte stream in memory order, so a
//! register's value is the big-endian message/hash word byte-swapped.

use crate::periph::Periph;

pub const BASE: u32 = 0x6003_B000;
const MODE: u32 = 0x00;
const T_LENGTH: u32 = 0x08;
const START: u32 = 0x10;
const CONTINUE: u32 = 0x14;
const BUSY: u32 = 0x18;
const DMA_START: u32 = 0x1C;
const DMA_CONTINUE: u32 = 0x20;
const H_MEM: u32 = 0x40;
const M_MEM: u32 = 0x80;

pub fn read(p: &mut Periph, off: u32) -> u32 {
    match off {
        BUSY => 0,
        START | CONTINUE | DMA_START | DMA_CONTINUE => 0,
        _ => p.get(BASE + off),
    }
}

pub fn write(p: &mut Periph, off: u32, v: u32) {
    match off {
        START | CONTINUE if v & 1 != 0 => process(p, off == START),
        START | CONTINUE => {}
        DMA_START | DMA_CONTINUE => {
            // DMA mode is not modelled; firmware that needs it will see a wrong digest
            p.note_unknown(BASE + off, true, v);
        }
        _ => p.set(BASE + off, v),
    }
}

fn be_words(p: &Periph, at: u32, n: usize) -> Vec<u32> {
    (0..n as u32).map(|i| p.get(BASE + at + i * 4).swap_bytes()).collect()
}

fn put_words(p: &mut Periph, at: u32, w: &[u32]) {
    for (i, v) in w.iter().enumerate() {
        p.set(BASE + at + i as u32 * 4, v.swap_bytes());
    }
}

fn process(p: &mut Periph, first: bool) {
    let mode = p.get(BASE + MODE) & 7;
    match mode {
        0 => {
            let mut h = if first { SHA1_IV.to_vec() } else { be_words(p, H_MEM, 5) };
            let m = be_words(p, M_MEM, 16);
            sha1_block(&mut h, &m);
            put_words(p, H_MEM, &h);
        }
        1 | 2 => {
            let iv = if mode == 1 { &SHA224_IV } else { &SHA256_IV };
            let mut h = if first { iv.to_vec() } else { be_words(p, H_MEM, 8) };
            let m = be_words(p, M_MEM, 16);
            sha256_block(&mut h, &m);
            put_words(p, H_MEM, &h);
        }
        _ => {
            let iv: [u64; 8] = match mode {
                3 => SHA384_IV,
                4 => SHA512_IV,
                5 => SHA512_224_IV,
                6 => SHA512_256_IV,
                _ => sha512t_iv(p.get(BASE + T_LENGTH) as usize),
            };
            let mut h: Vec<u64> = if first {
                iv.to_vec()
            } else {
                let w = be_words(p, H_MEM, 16);
                (0..8).map(|i| ((w[2 * i] as u64) << 32) | w[2 * i + 1] as u64).collect()
            };
            let w = be_words(p, M_MEM, 32);
            let m: Vec<u64> = (0..16).map(|i| ((w[2 * i] as u64) << 32) | w[2 * i + 1] as u64).collect();
            sha512_block(&mut h, &m);
            let out: Vec<u32> = h.iter().flat_map(|x| [(x >> 32) as u32, *x as u32]).collect();
            put_words(p, H_MEM, &out);
        }
    }
}

const SHA1_IV: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
const SHA224_IV: [u32; 8] = [0xc1059ed8, 0x367cd507, 0x3070dd17, 0xf70e5939, 0xffc00b31, 0x68581511, 0x64f98fa7, 0xbefa4fa4];
const SHA256_IV: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
const SHA384_IV: [u64; 8] = [
    0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939,
    0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4,
];
const SHA512_IV: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];
const SHA512_224_IV: [u64; 8] = [
    0x8c3d37c819544da2, 0x73e1996689dcd4d6, 0x1dfab7ae32ff9c82, 0x679dd514582f9fcf,
    0x0f6d2b697bd44da8, 0x77e36f7304c48942, 0x3f9d85a86a1d36c8, 0x1112e6ad91d692a1,
];
const SHA512_256_IV: [u64; 8] = [
    0x22312194fc2bf72c, 0x9f555fa3c84c64c2, 0x2393b86b6f53b151, 0x963877195940eabd,
    0x96283ee2a88effe3, 0xbe5e1e2553863992, 0x2b0199fc2c85b8aa, 0x0eb72ddc81c52ca2,
];

/// SHA-512/t initial value (FIPS 180-4 5.3.6).
fn sha512t_iv(t: usize) -> [u64; 8] {
    let mut h: Vec<u64> = SHA512_IV.iter().map(|x| x ^ 0xa5a5a5a5a5a5a5a5).collect();
    let mut msg = format!("SHA-512/{}", t).into_bytes();
    let bits = (msg.len() * 8) as u128;
    msg.push(0x80);
    msg.resize(112, 0);
    msg.extend_from_slice(&bits.to_be_bytes());
    let m: Vec<u64> = msg.chunks(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect();
    sha512_block(&mut h, &m);
    h.try_into().unwrap()
}

fn sha1_block(h: &mut [u32], m: &[u32]) {
    let mut w = [0u32; 80];
    w[..16].copy_from_slice(m);
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
    for (i, wi) in w.iter().enumerate() {
        let (f, k) = match i / 20 {
            0 => ((b & c) | (!b & d), 0x5A827999),
            1 => (b ^ c ^ d, 0x6ED9EBA1),
            2 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
            _ => (b ^ c ^ d, 0xCA62C1D6),
        };
        let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = t;
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
        *x = x.wrapping_add(y);
    }
}

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_block(h: &mut [u32], m: &[u32]) {
    let mut w = [0u32; 64];
    w[..16].copy_from_slice(m);
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let mut v = [h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]];
    for i in 0..64 {
        let [a, b, c, d, e, f, g, hh] = v;
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K256[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
    }
    for (x, y) in h.iter_mut().zip(v) {
        *x = x.wrapping_add(y);
    }
}

const K512: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538,
    0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118, 0xd807aa98a3030242, 0x12835b0145706fbe,
    0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2, 0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235,
    0xc19bf174cf692694, 0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5, 0x983e5152ee66dfab,
    0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725,
    0x06ca6351e003826f, 0x142929670a0e6e70, 0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed,
    0x53380d139d95b3df, 0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218,
    0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8, 0x19a4c116b8d2d0c8, 0x1e376c085141ab53,
    0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373,
    0x682e6ff3d6b2b8a3, 0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b, 0xca273eceea26619c,
    0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6,
    0x113f9804bef90dae, 0x1b710b35131c471b, 0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc,
    0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn sha512_block(h: &mut [u64], m: &[u64]) {
    let mut w = [0u64; 80];
    w[..16].copy_from_slice(m);
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let mut v = [h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]];
    for i in 0..80 {
        let [a, b, c, d, e, f, g, hh] = v;
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K512[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
    }
    for (x, y) in h.iter_mut().zip(v) {
        *x = x.wrapping_add(y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(msg: &[u8], block: usize) -> Vec<u8> {
        let mut m = msg.to_vec();
        let bits = (msg.len() * 8) as u128;
        m.push(0x80);
        let lenb = if block == 64 { 8 } else { 16 };
        while m.len() % block != block - lenb {
            m.push(0);
        }
        m.extend_from_slice(&bits.to_be_bytes()[16 - lenb..]);
        m
    }

    /// Hash through the register interface, the way ESP-IDF drives it.
    fn hw_hash(mode: u32, msg: &[u8]) -> Vec<u8> {
        let mut p = Periph::new();
        let block = if mode < 3 { 64 } else { 128 };
        write(&mut p, MODE, mode);
        for (i, b) in pad(msg, block).chunks(block).enumerate() {
            for (j, w) in b.chunks(4).enumerate() {
                write(&mut p, M_MEM + j as u32 * 4, u32::from_le_bytes(w.try_into().unwrap()));
            }
            write(&mut p, if i == 0 { START } else { CONTINUE }, 1);
            assert_eq!(read(&mut p, BUSY), 0);
        }
        let n = match mode { 0 => 20, 1 => 28, 2 => 32, 3 => 48, _ => 64 };
        (0..n as u32).map(|i| (read(&mut p, H_MEM + (i & !3)) >> ((i % 4) * 8)) as u8).collect()
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    #[test]
    fn digests() {
        let long = vec![b'a'; 1000];
        assert_eq!(hex(&hw_hash(0, b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&hw_hash(1, b"abc")), "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7");
        assert_eq!(hex(&hw_hash(2, b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&hw_hash(2, &long)), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
        assert_eq!(
            hex(&hw_hash(3, b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
        );
        assert_eq!(
            hex(&hw_hash(4, b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(sha512t_iv(256), SHA512_256_IV);
        assert_eq!(sha512t_iv(224), SHA512_224_IV);
    }
}
