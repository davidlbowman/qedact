//! AES-128 and AES-256 in GCM mode (FIPS 197, SP 800-38D).
//!
//! Rattle exposes no AES-NI or PCLMULQDQ: its `asm fn` has no AES instructions, and there is no
//! `core::arch`. So both are in software, and both are constant time:
//! - AES is bitsliced, after BearSSL's `aes_ct64`: four blocks at a time, as eight 64-bit words,
//!   with the S-box as Boyar and Peralta's circuit of ANDs and XORs. No table is read, so no
//!   index depends on the key or the data. The key schedule uses the same S-box.
//! - GHASH is BearSSL's `ghash_ctmul64`: carry-less products from integer multiplications of
//!   values with holes in them, so that carries fall into the holes and are masked away.
//!   x86-64's 64-bit `imul` takes the same time for any operands.

use crate::util::ct_eq;

fn sbox(q: &mut [u64; 8]) {
    let x0 = q[7];
    let x1 = q[6];
    let x2 = q[5];
    let x3 = q[4];
    let x4 = q[3];
    let x5 = q[2];
    let x6 = q[1];
    let x7 = q[0];

    let y14 = x3 ^ x5;
    let y13 = x0 ^ x6;
    let y9 = x0 ^ x3;
    let y8 = x0 ^ x5;
    let t0 = x1 ^ x2;
    let y1 = t0 ^ x7;
    let y4 = y1 ^ x3;
    let y12 = y13 ^ y14;
    let y2 = y1 ^ x0;
    let y5 = y1 ^ x6;
    let y3 = y5 ^ y8;
    let t1 = x4 ^ y12;
    let y15 = t1 ^ x5;
    let y20 = t1 ^ x1;
    let y6 = y15 ^ x7;
    let y10 = y15 ^ t0;
    let y11 = y20 ^ y9;
    let y7 = x7 ^ y11;
    let y17 = y10 ^ y11;
    let y19 = y10 ^ y8;
    let y16 = t0 ^ y11;
    let y21 = y13 ^ y16;
    let y18 = x0 ^ y16;

    let t2 = y12 & y15;
    let t3 = y3 & y6;
    let t4 = t3 ^ t2;
    let t5 = y4 & x7;
    let t6 = t5 ^ t2;
    let t7 = y13 & y16;
    let t8 = y5 & y1;
    let t9 = t8 ^ t7;
    let t10 = y2 & y7;
    let t11 = t10 ^ t7;
    let t12 = y9 & y11;
    let t13 = y14 & y17;
    let t14 = t13 ^ t12;
    let t15 = y8 & y10;
    let t16 = t15 ^ t12;
    let t17 = t4 ^ t14;
    let t18 = t6 ^ t16;
    let t19 = t9 ^ t14;
    let t20 = t11 ^ t16;
    let t21 = t17 ^ y20;
    let t22 = t18 ^ y19;
    let t23 = t19 ^ y21;
    let t24 = t20 ^ y18;

    let t25 = t21 ^ t22;
    let t26 = t21 & t23;
    let t27 = t24 ^ t26;
    let t28 = t25 & t27;
    let t29 = t28 ^ t22;
    let t30 = t23 ^ t24;
    let t31 = t22 ^ t26;
    let t32 = t31 & t30;
    let t33 = t32 ^ t24;
    let t34 = t23 ^ t33;
    let t35 = t27 ^ t33;
    let t36 = t24 & t35;
    let t37 = t36 ^ t34;
    let t38 = t27 ^ t36;
    let t39 = t29 & t38;
    let t40 = t25 ^ t39;

    let t41 = t40 ^ t37;
    let t42 = t29 ^ t33;
    let t43 = t29 ^ t40;
    let t44 = t33 ^ t37;
    let t45 = t42 ^ t41;
    let z0 = t44 & y15;
    let z1 = t37 & y6;
    let z2 = t33 & x7;
    let z3 = t43 & y16;
    let z4 = t40 & y1;
    let z5 = t29 & y7;
    let z6 = t42 & y11;
    let z7 = t45 & y17;
    let z8 = t41 & y10;
    let z9 = t44 & y12;
    let z10 = t37 & y3;
    let z11 = t33 & y4;
    let z12 = t43 & y13;
    let z13 = t40 & y5;
    let z14 = t29 & y2;
    let z15 = t42 & y9;
    let z16 = t45 & y14;
    let z17 = t41 & y8;

    let t46 = z15 ^ z16;
    let t47 = z10 ^ z11;
    let t48 = z5 ^ z13;
    let t49 = z9 ^ z10;
    let t50 = z2 ^ z12;
    let t51 = z2 ^ z5;
    let t52 = z7 ^ z8;
    let t53 = z0 ^ z3;
    let t54 = z6 ^ z7;
    let t55 = z16 ^ z17;
    let t56 = z12 ^ t48;
    let t57 = t50 ^ t53;
    let t58 = z4 ^ t46;
    let t59 = z3 ^ t54;
    let t60 = t46 ^ t57;
    let t61 = z14 ^ t57;
    let t62 = t52 ^ t58;
    let t63 = t49 ^ t58;
    let t64 = z4 ^ t59;
    let t65 = t61 ^ t62;
    let t66 = z1 ^ t63;
    let s0 = t59 ^ t63;
    let s6 = t56 ^ !t62;
    let s7 = t48 ^ !t60;
    let t67 = t64 ^ t65;
    let s3 = t53 ^ t66;
    let s4 = t51 ^ t66;
    let s5 = t47 ^ t65;
    let s1 = t64 ^ !s3;
    let s2 = t55 ^ !t67;

    q[7] = s0;
    q[6] = s1;
    q[5] = s2;
    q[4] = s3;
    q[3] = s4;
    q[2] = s5;
    q[1] = s6;
    q[0] = s7;
}

fn swapn(q: &mut [u64; 8], cl: u64, ch: u64, s: u32, x: usize, y: usize) {
    let a = q[x];
    let b = q[y];
    q[x] = (a & cl) | ((b & cl) << s);
    q[y] = ((a & ch) >> s) | (b & ch);
}

fn ortho(q: &mut [u64; 8]) {
    for (x, y) in [(0, 1), (2, 3), (4, 5), (6, 7)] {
        swapn(q, 0x5555555555555555, 0xAAAAAAAAAAAAAAAA, 1, x, y);
    }
    for (x, y) in [(0, 2), (1, 3), (4, 6), (5, 7)] {
        swapn(q, 0x3333333333333333, 0xCCCCCCCCCCCCCCCC, 2, x, y);
    }
    for (x, y) in [(0, 4), (1, 5), (2, 6), (3, 7)] {
        swapn(q, 0x0F0F0F0F0F0F0F0F, 0xF0F0F0F0F0F0F0F0, 4, x, y);
    }
}

fn interleave_in(w: &[u32]) -> (u64, u64) {
    let mut x = [w[0] as u64, w[1] as u64, w[2] as u64, w[3] as u64];
    for v in x.iter_mut() {
        *v |= *v << 16;
        *v &= 0x0000FFFF0000FFFF;
        *v |= *v << 8;
        *v &= 0x00FF00FF00FF00FF;
    }
    (x[0] | (x[2] << 8), x[1] | (x[3] << 8))
}

fn interleave_out(w: &mut [u32], q0: u64, q1: u64) {
    let mut x = [q0 & 0x00FF00FF00FF00FF, q1 & 0x00FF00FF00FF00FF, (q0 >> 8) & 0x00FF00FF00FF00FF, (q1 >> 8) & 0x00FF00FF00FF00FF];
    for v in x.iter_mut() {
        *v |= *v >> 8;
        *v &= 0x0000FFFF0000FFFF;
    }
    for i in 0..4 {
        w[i] = (x[i] as u32) | ((x[i] >> 16) as u32);
    }
}

fn sub_word(x: u32) -> u32 {
    let mut q = [0u64; 8];
    q[0] = x as u64;
    ortho(&mut q);
    sbox(&mut q);
    ortho(&mut q);
    q[0] as u32
}

const RCON: [u32; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1B, 0x36];

/// An expanded AES key, in bitsliced form.
#[derive(Clone)]
pub struct Aes {
    rounds: usize,
    keys: Vec<u64>,
}

fn add_round_key(q: &mut [u64; 8], k: &[u64]) {
    for i in 0..8 {
        q[i] ^= k[i];
    }
}

fn shift_rows(q: &mut [u64; 8]) {
    for i in 0..8 {
        let x = q[i];
        q[i] = (x & 0x000000000000FFFF)
            | ((x & 0x00000000FFF00000) >> 4)
            | ((x & 0x00000000000F0000) << 12)
            | ((x & 0x0000FF0000000000) >> 8)
            | ((x & 0x000000FF00000000) << 8)
            | ((x & 0xF000000000000000) >> 12)
            | ((x & 0x0FFF000000000000) << 4);
    }
}

fn rotr32(x: u64) -> u64 {
    x.rotate_left(32)
}

fn mix_columns(q: &mut [u64; 8]) {
    let [q0, q1, q2, q3, q4, q5, q6, q7] = *q;
    let r0 = q0.rotate_right(16);
    let r1 = q1.rotate_right(16);
    let r2 = q2.rotate_right(16);
    let r3 = q3.rotate_right(16);
    let r4 = q4.rotate_right(16);
    let r5 = q5.rotate_right(16);
    let r6 = q6.rotate_right(16);
    let r7 = q7.rotate_right(16);
    q[0] = q7 ^ r7 ^ r0 ^ rotr32(q0 ^ r0);
    q[1] = q0 ^ r0 ^ q7 ^ r7 ^ r1 ^ rotr32(q1 ^ r1);
    q[2] = q1 ^ r1 ^ r2 ^ rotr32(q2 ^ r2);
    q[3] = q2 ^ r2 ^ q7 ^ r7 ^ r3 ^ rotr32(q3 ^ r3);
    q[4] = q3 ^ r3 ^ q7 ^ r7 ^ r4 ^ rotr32(q4 ^ r4);
    q[5] = q4 ^ r4 ^ r5 ^ rotr32(q5 ^ r5);
    q[6] = q5 ^ r5 ^ r6 ^ rotr32(q6 ^ r6);
    q[7] = q6 ^ r6 ^ r7 ^ rotr32(q7 ^ r7);
}

impl Aes {
    /// The key must be 16 or 32 bytes (24 works too).
    pub fn new(key: &[u8]) -> Aes {
        let rounds = match key.len() {
            16 => 10,
            24 => 12,
            32 => 14,
            _ => panic!("AES key of {} bytes", key.len()),
        };
        let nk = key.len() / 4;
        let nkf = (rounds + 1) * 4;
        let mut skey = vec![0u32; nkf];
        for i in 0..nk {
            skey[i] = u32::from_le_bytes([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]]);
        }
        let mut tmp = skey[nk - 1];
        let (mut j, mut k) = (0, 0);
        for i in nk..nkf {
            if j == 0 {
                tmp = tmp.rotate_right(8);
                tmp = sub_word(tmp) ^ RCON[k];
            } else if nk > 6 && j == 4 {
                tmp = sub_word(tmp);
            }
            tmp ^= skey[i - nk];
            skey[i] = tmp;
            j += 1;
            if j == nk {
                j = 0;
                k += 1;
            }
        }
        let mut keys = vec![0u64; nkf * 2];
        let mut i = 0;
        while i < nkf {
            let mut q = [0u64; 8];
            let (a, b) = interleave_in(&skey[i..i + 4]);
            q[0] = a;
            q[4] = b;
            q[1] = a;
            q[2] = a;
            q[3] = a;
            q[5] = b;
            q[6] = b;
            q[7] = b;
            ortho(&mut q);
            let c0 = (q[0] & 0x1111111111111111) | (q[1] & 0x2222222222222222) | (q[2] & 0x4444444444444444) | (q[3] & 0x8888888888888888);
            let c1 = (q[4] & 0x1111111111111111) | (q[5] & 0x2222222222222222) | (q[6] & 0x4444444444444444) | (q[7] & 0x8888888888888888);
            // Expand each compressed word into four, one per bit position.
            let v = i * 2;
            for (u, c) in [(0, c0), (4, c1)] {
                let x0 = c & 0x1111111111111111;
                let x1 = (c & 0x2222222222222222) >> 1;
                let x2 = (c & 0x4444444444444444) >> 2;
                let x3 = (c & 0x8888888888888888) >> 3;
                keys[v + u] = (x0 << 4).wrapping_sub(x0);
                keys[v + u + 1] = (x1 << 4).wrapping_sub(x1);
                keys[v + u + 2] = (x2 << 4).wrapping_sub(x2);
                keys[v + u + 3] = (x3 << 4).wrapping_sub(x3);
            }
            i += 4;
        }
        Aes { rounds, keys }
    }

    fn encrypt_sliced(&self, q: &mut [u64; 8]) {
        add_round_key(q, &self.keys[0..8]);
        for u in 1..self.rounds {
            sbox(q);
            shift_rows(q);
            mix_columns(q);
            add_round_key(q, &self.keys[u * 8..u * 8 + 8]);
        }
        sbox(q);
        shift_rows(q);
        add_round_key(q, &self.keys[self.rounds * 8..self.rounds * 8 + 8]);
    }

    /// Encrypts up to four blocks at once, in place.
    pub fn encrypt4(&self, blocks: &mut [[u8; 16]; 4]) {
        let mut w = [0u32; 16];
        for b in 0..4 {
            for i in 0..4 {
                let s = &blocks[b][4 * i..4 * i + 4];
                w[b * 4 + i] = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            }
        }
        let mut q = [0u64; 8];
        for b in 0..4 {
            let (x, y) = interleave_in(&w[b * 4..b * 4 + 4]);
            q[b] = x;
            q[b + 4] = y;
        }
        ortho(&mut q);
        self.encrypt_sliced(&mut q);
        ortho(&mut q);
        for b in 0..4 {
            interleave_out(&mut w[b * 4..b * 4 + 4], q[b], q[b + 4]);
        }
        for b in 0..4 {
            for i in 0..4 {
                blocks[b][4 * i..4 * i + 4].copy_from_slice(&w[b * 4 + i].to_le_bytes());
            }
        }
    }

    pub fn encrypt_block(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut blocks = [*block, [0; 16], [0; 16], [0; 16]];
        self.encrypt4(&mut blocks);
        blocks[0]
    }
}

fn bmul64(x: u64, y: u64) -> u64 {
    let x0 = x & 0x1111111111111111;
    let x1 = x & 0x2222222222222222;
    let x2 = x & 0x4444444444444444;
    let x3 = x & 0x8888888888888888;
    let y0 = y & 0x1111111111111111;
    let y1 = y & 0x2222222222222222;
    let y2 = y & 0x4444444444444444;
    let y3 = y & 0x8888888888888888;
    let m = |a: u64, b: u64| a.wrapping_mul(b);
    let z0 = m(x0, y0) ^ m(x1, y3) ^ m(x2, y2) ^ m(x3, y1);
    let z1 = m(x0, y1) ^ m(x1, y0) ^ m(x2, y3) ^ m(x3, y2);
    let z2 = m(x0, y2) ^ m(x1, y1) ^ m(x2, y0) ^ m(x3, y3);
    let z3 = m(x0, y3) ^ m(x1, y2) ^ m(x2, y1) ^ m(x3, y0);
    (z0 & 0x1111111111111111) | (z1 & 0x2222222222222222) | (z2 & 0x4444444444444444) | (z3 & 0x8888888888888888)
}

fn rev64(mut x: u64) -> u64 {
    x = ((x & 0x5555555555555555) << 1) | ((x >> 1) & 0x5555555555555555);
    x = ((x & 0x3333333333333333) << 2) | ((x >> 2) & 0x3333333333333333);
    x = ((x & 0x0F0F0F0F0F0F0F0F) << 4) | ((x >> 4) & 0x0F0F0F0F0F0F0F0F);
    x = ((x & 0x00FF00FF00FF00FF) << 8) | ((x >> 8) & 0x00FF00FF00FF00FF);
    x = ((x & 0x0000FFFF0000FFFF) << 16) | ((x >> 16) & 0x0000FFFF0000FFFF);
    x.rotate_left(32)
}

fn be64(b: &[u8]) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[..8]);
    u64::from_be_bytes(a)
}

/// GHASH's running value, under a hash key `H`.
#[derive(Clone)]
pub struct Ghash {
    h0: u64,
    h1: u64,
    y0: u64,
    y1: u64,
}

impl Ghash {
    pub fn new(h: &[u8; 16]) -> Ghash {
        Ghash { h1: be64(&h[0..8]), h0: be64(&h[8..16]), y0: 0, y1: 0 }
    }

    fn block(&mut self, b: &[u8]) {
        let (h0, h1) = (self.h0, self.h1);
        let h0r = rev64(h0);
        let h1r = rev64(h1);
        let h2 = h0 ^ h1;
        let h2r = h0r ^ h1r;
        let y1 = self.y1 ^ be64(&b[0..8]);
        let y0 = self.y0 ^ be64(&b[8..16]);
        let y0r = rev64(y0);
        let y1r = rev64(y1);
        let y2 = y0 ^ y1;
        let y2r = y0r ^ y1r;
        let z0 = bmul64(y0, h0);
        let z1 = bmul64(y1, h1);
        let mut z2 = bmul64(y2, h2);
        let mut z0h = bmul64(y0r, h0r);
        let mut z1h = bmul64(y1r, h1r);
        let mut z2h = bmul64(y2r, h2r);
        z2 ^= z0 ^ z1;
        z2h ^= z0h ^ z1h;
        z0h = rev64(z0h) >> 1;
        z1h = rev64(z1h) >> 1;
        z2h = rev64(z2h) >> 1;
        let mut v0 = z0;
        let mut v1 = z0h ^ z2;
        let mut v2 = z1 ^ z2h;
        let mut v3 = z1h;
        v3 = (v3 << 1) | (v2 >> 63);
        v2 = (v2 << 1) | (v1 >> 63);
        v1 = (v1 << 1) | (v0 >> 63);
        v0 <<= 1;
        v2 ^= v0 ^ (v0 >> 1) ^ (v0 >> 2) ^ (v0 >> 7);
        v1 ^= (v0 << 63) ^ (v0 << 62) ^ (v0 << 57);
        v3 ^= v1 ^ (v1 >> 1) ^ (v1 >> 2) ^ (v1 >> 7);
        v2 ^= (v1 << 63) ^ (v1 << 62) ^ (v1 << 57);
        self.y0 = v2;
        self.y1 = v3;
    }

    /// Absorbs `data`, padded with zeros to a whole number of blocks.
    pub fn update_padded(&mut self, data: &[u8]) {
        let mut chunks = data.chunks_exact(16);
        for c in &mut chunks {
            self.block(c);
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut last = [0u8; 16];
            last[..rest.len()].copy_from_slice(rest);
            self.block(&last);
        }
    }

    pub fn finish(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..8].copy_from_slice(&self.y1.to_be_bytes());
        out[8..].copy_from_slice(&self.y0.to_be_bytes());
        out
    }
}

/// AES-GCM with a 96-bit nonce and a 128-bit tag.
#[derive(Clone)]
pub struct AesGcm {
    aes: Aes,
    h: [u8; 16],
}

impl AesGcm {
    pub fn new(key: &[u8]) -> AesGcm {
        let aes = Aes::new(key);
        let h = aes.encrypt_block(&[0u8; 16]);
        AesGcm { aes, h }
    }

    /// XORs `data` with the key stream from counter block `J0 + 1`, and returns `E(K, J0)`.
    fn ctr(&self, nonce: &[u8; 12], data: &mut [u8]) -> [u8; 16] {
        let mut counter: u32 = 2;
        let mut j0 = [0u8; 16];
        j0[..12].copy_from_slice(nonce);
        j0[15] = 1;
        let mut first = [j0, [0; 16], [0; 16], [0; 16]];
        let mut tag_mask = [0u8; 16];
        let mut i = 0;
        let mut started = false;
        loop {
            let mut blocks = [[0u8; 16]; 4];
            let mut lanes = 0;
            if !started {
                // The first call also makes E(K, J0).
                first[1][..12].copy_from_slice(nonce);
                first[1][12..].copy_from_slice(&counter.to_be_bytes());
                counter = counter.wrapping_add(1);
                first[2][..12].copy_from_slice(nonce);
                first[2][12..].copy_from_slice(&counter.to_be_bytes());
                counter = counter.wrapping_add(1);
                first[3][..12].copy_from_slice(nonce);
                first[3][12..].copy_from_slice(&counter.to_be_bytes());
                counter = counter.wrapping_add(1);
                self.aes.encrypt4(&mut first);
                tag_mask = first[0];
                blocks[0] = first[1];
                blocks[1] = first[2];
                blocks[2] = first[3];
                lanes = 3;
                started = true;
            } else {
                for b in blocks.iter_mut() {
                    b[..12].copy_from_slice(nonce);
                    b[12..].copy_from_slice(&counter.to_be_bytes());
                    counter = counter.wrapping_add(1);
                }
                self.aes.encrypt4(&mut blocks);
                lanes = 4;
            }
            for b in 0..lanes {
                if i >= data.len() {
                    return tag_mask;
                }
                let n = (data.len() - i).min(16);
                for j in 0..n {
                    data[i + j] ^= blocks[b][j];
                }
                i += n;
            }
            if i >= data.len() {
                return tag_mask;
            }
        }
    }

    fn tag(&self, aad: &[u8], ciphertext: &[u8], mask: &[u8; 16]) -> [u8; 16] {
        let mut g = Ghash::new(&self.h);
        g.update_padded(aad);
        g.update_padded(ciphertext);
        let mut lengths = [0u8; 16];
        lengths[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
        lengths[8..].copy_from_slice(&((ciphertext.len() as u64) * 8).to_be_bytes());
        g.block(&lengths);
        let mut t = g.finish();
        for i in 0..16 {
            t[i] ^= mask[i];
        }
        t
    }

    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let mut out = plaintext.to_vec();
        let mask = self.ctr(nonce, &mut out);
        let tag = self.tag(aad, &out, &mask);
        out.extend_from_slice(&tag);
        out
    }

    pub fn open(&self, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < 16 {
            return None;
        }
        let (ciphertext, tag) = sealed.split_at(sealed.len() - 16);
        let mut out = ciphertext.to_vec();
        let mask = self.ctr(nonce, &mut out);
        let expected = self.tag(aad, ciphertext, &mask);
        if !ct_eq(&expected, tag) {
            return None;
        }
        Some(out)
    }
}
