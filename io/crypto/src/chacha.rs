//! ChaCha20, Poly1305 and their AEAD, as in RFC 8439.
//!
//! Constant time: ChaCha20 is additions, rotations and xors of 32-bit words. Poly1305 keeps its
//! accumulator in three limbs of 44, 44 and 42 bits, multiplies them as 128-bit products, and
//! makes its last reduction by masks, never by a branch on the value. The tag is compared by
//! `util::ct_eq`.

use crate::util::ct_eq;

fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// One 64-byte block of ChaCha20's key stream.
pub fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut input = [0u32; 16];
    input[0] = 0x61707865;
    input[1] = 0x3320646e;
    input[2] = 0x79622d32;
    input[3] = 0x6b206574;
    for i in 0..8 {
        input[4 + i] = le32(&key[4 * i..]);
    }
    input[12] = counter;
    for i in 0..3 {
        input[13 + i] = le32(&nonce[4 * i..]);
    }
    let mut s = input;
    for _ in 0..10 {
        quarter(&mut s, 0, 4, 8, 12);
        quarter(&mut s, 1, 5, 9, 13);
        quarter(&mut s, 2, 6, 10, 14);
        quarter(&mut s, 3, 7, 11, 15);
        quarter(&mut s, 0, 5, 10, 15);
        quarter(&mut s, 1, 6, 11, 12);
        quarter(&mut s, 2, 7, 8, 13);
        quarter(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[4 * i..4 * i + 4].copy_from_slice(&s[i].wrapping_add(input[i]).to_le_bytes());
    }
    out
}

/// XORs `data` with the key stream that starts at block `counter`.
pub fn chacha20_xor(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut block = counter;
    let mut i = 0;
    while i < data.len() {
        let stream = chacha20_block(key, block, nonce);
        let n = (data.len() - i).min(64);
        for j in 0..n {
            data[i + j] ^= stream[j];
        }
        i += n;
        block = block.wrapping_add(1);
    }
}

/// Poly1305 with a one-time key.
pub struct Poly1305 {
    r: [u64; 3],
    s: [u64; 2],
    h: [u64; 3],
    buffer: [u8; 16],
    filled: usize,
}

const M44: u64 = (1 << 44) - 1;
const M42: u64 = (1 << 42) - 1;

impl Poly1305 {
    pub fn new(key: &[u8; 32]) -> Poly1305 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&key[0..8]);
        let t0 = u64::from_le_bytes(a);
        a.copy_from_slice(&key[8..16]);
        let t1 = u64::from_le_bytes(a);
        // r is clamped, as the RFC asks.
        let r0 = t0 & 0xffc0fffffff;
        let r1 = ((t0 >> 44) | (t1 << 20)) & 0xfffffc0ffff;
        let r2 = (t1 >> 24) & 0x00ffffffc0f;
        a.copy_from_slice(&key[16..24]);
        let s0 = u64::from_le_bytes(a);
        a.copy_from_slice(&key[24..32]);
        let s1 = u64::from_le_bytes(a);
        Poly1305 { r: [r0, r1, r2], s: [s0, s1], h: [0; 3], buffer: [0; 16], filled: 0 }
    }

    /// Adds a 16-byte block, with `high` as its 129th bit (1 for a full block).
    fn block(&mut self, m: &[u8], high: u64) {
        let mut a = [0u8; 8];
        a.copy_from_slice(&m[0..8]);
        let t0 = u64::from_le_bytes(a);
        a.copy_from_slice(&m[8..16]);
        let t1 = u64::from_le_bytes(a);
        let [r0, r1, r2] = self.r;
        let s1 = r1.wrapping_mul(5 << 2);
        let s2 = r2.wrapping_mul(5 << 2);
        let mut h0 = self.h[0].wrapping_add(t0 & M44);
        let mut h1 = self.h[1].wrapping_add(((t0 >> 44) | (t1 << 20)) & M44);
        let mut h2 = self.h[2].wrapping_add(((t1 >> 24) & M42) | (high << 40));
        let w = |a: u64, b: u64| (a as u128).wrapping_mul(b as u128);
        let d0 = w(h0, r0).wrapping_add(w(h1, s2)).wrapping_add(w(h2, s1));
        let d1 = w(h0, r1).wrapping_add(w(h1, r0)).wrapping_add(w(h2, s2));
        let d2 = w(h0, r2).wrapping_add(w(h1, r1)).wrapping_add(w(h2, r0));
        let mut c = (d0 >> 44) as u64;
        h0 = (d0 as u64) & M44;
        let d1 = d1.wrapping_add(c as u128);
        c = (d1 >> 44) as u64;
        h1 = (d1 as u64) & M44;
        let d2 = d2.wrapping_add(c as u128);
        c = (d2 >> 42) as u64;
        h2 = (d2 as u64) & M42;
        h0 = h0.wrapping_add(c.wrapping_mul(5));
        c = h0 >> 44;
        h0 &= M44;
        h1 = h1.wrapping_add(c);
        self.h = [h0, h1, h2];
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut rest = data;
        if self.filled > 0 {
            let take = (16 - self.filled).min(rest.len());
            self.buffer[self.filled..self.filled + take].copy_from_slice(&rest[..take]);
            self.filled += take;
            rest = &rest[take..];
            if self.filled < 16 {
                return;
            }
            let b = self.buffer;
            self.block(&b, 1);
            self.filled = 0;
        }
        while rest.len() >= 16 {
            self.block(&rest[..16], 1);
            rest = &rest[16..];
        }
        self.buffer[..rest.len()].copy_from_slice(rest);
        self.filled = rest.len();
    }

    pub fn finish(mut self) -> [u8; 16] {
        if self.filled > 0 {
            let mut last = [0u8; 16];
            last[..self.filled].copy_from_slice(&self.buffer[..self.filled]);
            last[self.filled] = 1;
            self.block(&last, 0);
        }
        let [mut h0, mut h1, mut h2] = self.h;
        // Carry fully.
        let mut c = h1 >> 44;
        h1 &= M44;
        h2 = h2.wrapping_add(c);
        c = h2 >> 42;
        h2 &= M42;
        h0 = h0.wrapping_add(c.wrapping_mul(5));
        c = h0 >> 44;
        h0 &= M44;
        h1 = h1.wrapping_add(c);
        c = h1 >> 44;
        h1 &= M44;
        h2 = h2.wrapping_add(c);
        c = h2 >> 42;
        h2 &= M42;
        h0 = h0.wrapping_add(c.wrapping_mul(5));
        c = h0 >> 44;
        h0 &= M44;
        h1 = h1.wrapping_add(c);
        // g = h + 5 - 2^130; keep g if it didn't borrow, by a mask.
        let mut g0 = h0.wrapping_add(5);
        c = g0 >> 44;
        g0 &= M44;
        let mut g1 = h1.wrapping_add(c);
        c = g1 >> 44;
        g1 &= M44;
        let g2 = h2.wrapping_add(c).wrapping_sub(1 << 42);
        let keep_g = (g2 >> 63).wrapping_sub(1); // all ones if g2 didn't go negative
        let g2 = g2 & M42;
        h0 = (h0 & !keep_g) | (g0 & keep_g);
        h1 = (h1 & !keep_g) | (g1 & keep_g);
        h2 = (h2 & !keep_g) | (g2 & keep_g);
        // h + s, mod 2^128.
        let [s0, s1] = self.s;
        let lo = h0 | (h1 << 44);
        let hi = (h1 >> 20) | (h2 << 24);
        let (lo, carry) = lo.overflowing_add(s0);
        let hi = hi.wrapping_add(s1).wrapping_add(carry as u64);
        let mut out = [0u8; 16];
        out[..8].copy_from_slice(&lo.to_le_bytes());
        out[8..].copy_from_slice(&hi.to_le_bytes());
        out
    }
}

fn pad16(mac: &mut Poly1305, length: usize) {
    if length % 16 != 0 {
        mac.update(&[0u8; 16][..16 - length % 16]);
    }
}

fn aead_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&block[..32]);
    let mut mac = Poly1305::new(&otk);
    mac.update(aad);
    pad16(&mut mac, aad.len());
    mac.update(ciphertext);
    pad16(&mut mac, ciphertext.len());
    mac.update(&(aad.len() as u64).to_le_bytes());
    mac.update(&(ciphertext.len() as u64).to_le_bytes());
    mac.finish()
}

/// AEAD_CHACHA20_POLY1305: the ciphertext with its 16-byte tag appended.
pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut out = plaintext.to_vec();
    chacha20_xor(key, 1, nonce, &mut out);
    let tag = aead_tag(key, nonce, aad, &out);
    out.extend_from_slice(&tag);
    out
}

/// The plaintext of a sealed message, or `None` if its tag is wrong.
pub fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 {
        return None;
    }
    let (ciphertext, tag) = sealed.split_at(sealed.len() - 16);
    let expected = aead_tag(key, nonce, aad, ciphertext);
    if !ct_eq(&expected, tag) {
        return None;
    }
    let mut out = ciphertext.to_vec();
    chacha20_xor(key, 1, nonce, &mut out);
    Some(out)
}
