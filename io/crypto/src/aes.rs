use crate::constant_time;
use crate::secret::wipe;
use crate::words::{load_u32_le, load_u64_be};

const BLOCK_SIZE: usize = 16;
const TAG_SIZE: usize = 16;
const LANES: usize = 4;
const ROUND_CONSTANTS: [u32; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1B, 0x36];

type Block = [u8; BLOCK_SIZE];

fn sub_bytes(q: &mut [u64; 8]) {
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

fn swap_bit_groups(q: &mut [u64; 8], low_mask: u64, high_mask: u64, shift: u32, x: usize, y: usize) {
    let a = q[x];
    let b = q[y];
    q[x] = (a & low_mask) | ((b & low_mask) << shift);
    q[y] = ((a & high_mask) >> shift) | (b & high_mask);
}

fn orthogonalize(q: &mut [u64; 8]) {
    for (x, y) in [(0, 1), (2, 3), (4, 5), (6, 7)] {
        swap_bit_groups(q, 0x5555555555555555, 0xAAAAAAAAAAAAAAAA, 1, x, y);
    }
    for (x, y) in [(0, 2), (1, 3), (4, 6), (5, 7)] {
        swap_bit_groups(q, 0x3333333333333333, 0xCCCCCCCCCCCCCCCC, 2, x, y);
    }
    for (x, y) in [(0, 4), (1, 5), (2, 6), (3, 7)] {
        swap_bit_groups(q, 0x0F0F0F0F0F0F0F0F, 0xF0F0F0F0F0F0F0F0, 4, x, y);
    }
}

fn interleave_in(words: &[u32]) -> (u64, u64) {
    let mut spread = [words[0] as u64, words[1] as u64, words[2] as u64, words[3] as u64];
    for word in spread.iter_mut() {
        *word |= *word << 16;
        *word &= 0x0000FFFF0000FFFF;
        *word |= *word << 8;
        *word &= 0x00FF00FF00FF00FF;
    }
    (spread[0] | (spread[2] << 8), spread[1] | (spread[3] << 8))
}

fn interleave_out(words: &mut [u32], q0: u64, q1: u64) {
    let mut gathered = [q0 & 0x00FF00FF00FF00FF, q1 & 0x00FF00FF00FF00FF, (q0 >> 8) & 0x00FF00FF00FF00FF, (q1 >> 8) & 0x00FF00FF00FF00FF];
    for word in gathered.iter_mut() {
        *word |= *word >> 8;
        *word &= 0x0000FFFF0000FFFF;
    }
    for i in 0..4 {
        words[i] = (gathered[i] as u32) | ((gathered[i] >> 16) as u32);
    }
}

fn sub_word(word: u32) -> u32 {
    let mut q = [0u64; 8];
    q[0] = word as u64;
    orthogonalize(&mut q);
    sub_bytes(&mut q);
    orthogonalize(&mut q);
    q[0] as u32
}

fn add_round_key(q: &mut [u64; 8], round_key: &[u64]) {
    for i in 0..8 {
        q[i] ^= round_key[i];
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

fn swap_halves(x: u64) -> u64 {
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
    q[0] = q7 ^ r7 ^ r0 ^ swap_halves(q0 ^ r0);
    q[1] = q0 ^ r0 ^ q7 ^ r7 ^ r1 ^ swap_halves(q1 ^ r1);
    q[2] = q1 ^ r1 ^ r2 ^ swap_halves(q2 ^ r2);
    q[3] = q2 ^ r2 ^ q7 ^ r7 ^ r3 ^ swap_halves(q3 ^ r3);
    q[4] = q3 ^ r3 ^ q7 ^ r7 ^ r4 ^ swap_halves(q4 ^ r4);
    q[5] = q4 ^ r4 ^ r5 ^ swap_halves(q5 ^ r5);
    q[6] = q5 ^ r5 ^ r6 ^ swap_halves(q6 ^ r6);
    q[7] = q6 ^ r6 ^ r7 ^ swap_halves(q7 ^ r7);
}

fn expand_key_schedule(key: &[u8], rounds: usize) -> Vec<u32> {
    let key_words = key.len() / 4;
    let schedule_words = (rounds + 1) * 4;
    let mut schedule = vec![0u32; schedule_words];
    for i in 0..key_words {
        schedule[i] = load_u32_le(&key[4 * i..]);
    }
    let mut word = schedule[key_words - 1];
    for i in key_words..schedule_words {
        let position_in_key = i % key_words;
        if position_in_key == 0 {
            word = sub_word(word.rotate_right(8)) ^ ROUND_CONSTANTS[i / key_words - 1];
        } else if key_words > 6 && position_in_key == 4 {
            word = sub_word(word);
        }
        word ^= schedule[i - key_words];
        schedule[i] = word;
    }
    schedule
}

fn bitsliced_round_key(words: &[u32]) -> [u64; 8] {
    let (a, b) = interleave_in(words);
    let mut q = [a, a, a, a, b, b, b, b];
    orthogonalize(&mut q);
    let compressed = [
        (q[0] & 0x1111111111111111) | (q[1] & 0x2222222222222222) | (q[2] & 0x4444444444444444) | (q[3] & 0x8888888888888888),
        (q[4] & 0x1111111111111111) | (q[5] & 0x2222222222222222) | (q[6] & 0x4444444444444444) | (q[7] & 0x8888888888888888),
    ];
    let mut round_key = [0u64; 8];
    for (half, word) in compressed.iter().enumerate() {
        for bit in 0..4 {
            let spread = (word >> bit) & 0x1111111111111111;
            round_key[4 * half + bit] = (spread << 4).wrapping_sub(spread);
        }
    }
    round_key
}

#[derive(Clone)]
pub(crate) struct Aes {
    rounds: usize,
    round_keys: Vec<u64>,
}

impl Aes {
    pub(crate) fn new(key: &[u8]) -> Aes {
        let rounds = match key.len() {
            16 => 10,
            24 => 12,
            32 => 14,
            _ => panic!("AES key of {} bytes", key.len()),
        };
        let schedule = expand_key_schedule(key, rounds);
        let mut round_keys = Vec::with_capacity(schedule.len() * 2);
        for words in schedule.chunks(4) {
            round_keys.extend_from_slice(&bitsliced_round_key(words));
        }
        Aes { rounds, round_keys }
    }

    fn round_key(&self, round: usize) -> &[u64] {
        &self.round_keys[round * 8..round * 8 + 8]
    }

    fn encrypt_bitsliced(&self, q: &mut [u64; 8]) {
        add_round_key(q, self.round_key(0));
        for round in 1..self.rounds {
            sub_bytes(q);
            shift_rows(q);
            mix_columns(q);
            add_round_key(q, self.round_key(round));
        }
        sub_bytes(q);
        shift_rows(q);
        add_round_key(q, self.round_key(self.rounds));
    }

    fn encrypt_lanes(&self, blocks: &mut [Block; LANES]) {
        let mut words = [0u32; 16];
        for lane in 0..LANES {
            for i in 0..4 {
                words[lane * 4 + i] = load_u32_le(&blocks[lane][4 * i..]);
            }
        }
        let mut q = [0u64; 8];
        for lane in 0..LANES {
            (q[lane], q[lane + 4]) = interleave_in(&words[lane * 4..lane * 4 + 4]);
        }
        orthogonalize(&mut q);
        self.encrypt_bitsliced(&mut q);
        orthogonalize(&mut q);
        for lane in 0..LANES {
            interleave_out(&mut words[lane * 4..lane * 4 + 4], q[lane], q[lane + 4]);
        }
        for lane in 0..LANES {
            for i in 0..4 {
                blocks[lane][4 * i..4 * i + 4].copy_from_slice(&words[lane * 4 + i].to_le_bytes());
            }
        }
    }

    pub(crate) fn encrypt_block(&self, block: &Block) -> Block {
        let mut blocks = [*block, [0; BLOCK_SIZE], [0; BLOCK_SIZE], [0; BLOCK_SIZE]];
        self.encrypt_lanes(&mut blocks);
        blocks[0]
    }
}

fn carryless_multiply(x: u64, y: u64) -> u64 {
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

fn reverse_bits(mut x: u64) -> u64 {
    x = ((x & 0x5555555555555555) << 1) | ((x >> 1) & 0x5555555555555555);
    x = ((x & 0x3333333333333333) << 2) | ((x >> 2) & 0x3333333333333333);
    x = ((x & 0x0F0F0F0F0F0F0F0F) << 4) | ((x >> 4) & 0x0F0F0F0F0F0F0F0F);
    x = ((x & 0x00FF00FF00FF00FF) << 8) | ((x >> 8) & 0x00FF00FF00FF00FF);
    x = ((x & 0x0000FFFF0000FFFF) << 16) | ((x >> 16) & 0x0000FFFF0000FFFF);
    x.rotate_left(32)
}

impl Drop for Aes {
    fn drop(&mut self) {
        wipe(&mut self.round_keys);
    }
}

#[derive(Clone)]
struct Ghash {
    h0: u64,
    h1: u64,
    y0: u64,
    y1: u64,
}

impl Ghash {
    fn new(hash_key: &Block) -> Ghash {
        Ghash { h1: load_u64_be(&hash_key[0..8]), h0: load_u64_be(&hash_key[8..16]), y0: 0, y1: 0 }
    }

    fn absorb_block(&mut self, block: &[u8]) {
        let (h0, h1) = (self.h0, self.h1);
        let h0r = reverse_bits(h0);
        let h1r = reverse_bits(h1);
        let h2 = h0 ^ h1;
        let h2r = h0r ^ h1r;
        let y1 = self.y1 ^ load_u64_be(&block[0..8]);
        let y0 = self.y0 ^ load_u64_be(&block[8..16]);
        let y0r = reverse_bits(y0);
        let y1r = reverse_bits(y1);
        let y2 = y0 ^ y1;
        let y2r = y0r ^ y1r;
        let z0 = carryless_multiply(y0, h0);
        let z1 = carryless_multiply(y1, h1);
        let mut z2 = carryless_multiply(y2, h2);
        let mut z0h = carryless_multiply(y0r, h0r);
        let mut z1h = carryless_multiply(y1r, h1r);
        let mut z2h = carryless_multiply(y2r, h2r);
        z2 ^= z0 ^ z1;
        z2h ^= z0h ^ z1h;
        z0h = reverse_bits(z0h) >> 1;
        z1h = reverse_bits(z1h) >> 1;
        z2h = reverse_bits(z2h) >> 1;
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

    fn absorb_padded(&mut self, data: &[u8]) {
        for chunk in data.chunks(BLOCK_SIZE) {
            let mut block = [0u8; BLOCK_SIZE];
            block[..chunk.len()].copy_from_slice(chunk);
            self.absorb_block(&block);
        }
    }

    fn finish(&self) -> Block {
        let mut digest = [0u8; BLOCK_SIZE];
        digest[..8].copy_from_slice(&self.y1.to_be_bytes());
        digest[8..].copy_from_slice(&self.y0.to_be_bytes());
        digest
    }
}

fn counter_block(nonce: &[u8; 12], counter: u32) -> Block {
    let mut block = [0u8; BLOCK_SIZE];
    block[..12].copy_from_slice(nonce);
    block[12..].copy_from_slice(&counter.to_be_bytes());
    block
}

#[derive(Clone)]
pub struct AesGcm {
    aes: Aes,
    hash_key: Block,
}

impl Drop for AesGcm {
    fn drop(&mut self) {
        wipe(&mut self.hash_key);
    }
}

impl Drop for Ghash {
    fn drop(&mut self) {
        self.h0 = 0;
        self.h1 = 0;
        std::hint::black_box(&*self);
    }
}

impl AesGcm {
    pub fn new(key: &[u8]) -> AesGcm {
        let aes = Aes::new(key);
        let hash_key = aes.encrypt_block(&[0u8; BLOCK_SIZE]);
        AesGcm { aes, hash_key }
    }

    fn apply_keystream_returning_tag_mask(&self, nonce: &[u8; 12], data: &mut [u8]) -> Block {
        let mut tag_mask = [0u8; BLOCK_SIZE];
        let mut counter: u32 = 1;
        let mut offset = 0;
        let mut first_batch = true;
        while first_batch || offset < data.len() {
            let mut blocks = [[0u8; BLOCK_SIZE]; LANES];
            for block in blocks.iter_mut() {
                *block = counter_block(nonce, counter);
                counter = counter.wrapping_add(1);
            }
            self.aes.encrypt_lanes(&mut blocks);
            let keystream: &[Block] = if first_batch {
                tag_mask = blocks[0];
                &blocks[1..]
            } else {
                &blocks[..]
            };
            first_batch = false;
            for key_block in keystream {
                let end = (offset + BLOCK_SIZE).min(data.len());
                for (byte, key_byte) in data[offset..end].iter_mut().zip(key_block.iter()) {
                    *byte ^= key_byte;
                }
                offset = end;
            }
        }
        tag_mask
    }

    fn tag(&self, aad: &[u8], ciphertext: &[u8], tag_mask: &Block) -> Block {
        let mut ghash = Ghash::new(&self.hash_key);
        ghash.absorb_padded(aad);
        ghash.absorb_padded(ciphertext);
        let mut bit_lengths = [0u8; BLOCK_SIZE];
        bit_lengths[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
        bit_lengths[8..].copy_from_slice(&((ciphertext.len() as u64) * 8).to_be_bytes());
        ghash.absorb_block(&bit_lengths);
        let mut tag = ghash.finish();
        for i in 0..TAG_SIZE {
            tag[i] ^= tag_mask[i];
        }
        tag
    }

    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let mut sealed = plaintext.to_vec();
        let tag_mask = self.apply_keystream_returning_tag_mask(nonce, &mut sealed);
        let tag = self.tag(aad, &sealed, &tag_mask);
        sealed.extend_from_slice(&tag);
        sealed
    }

    pub fn open(&self, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < TAG_SIZE {
            return None;
        }
        let (ciphertext, tag) = sealed.split_at(sealed.len() - TAG_SIZE);
        let mut plaintext = ciphertext.to_vec();
        let tag_mask = self.apply_keystream_returning_tag_mask(nonce, &mut plaintext);
        if !constant_time::equal(&self.tag(aad, ciphertext, &tag_mask), tag) {
            return None;
        }
        Some(plaintext)
    }
}
