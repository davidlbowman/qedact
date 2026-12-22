use crate::block_buffer::BlockBuffer;
use crate::constant_time;
use crate::words::{load_u32_le, load_u64_le};

const EXPAND_32_BYTE_K: [u32; 4] = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];
const KEYSTREAM_BLOCK_SIZE: usize = 64;
const TAG_SIZE: usize = 16;
const FIRST_PAYLOAD_BLOCK: u32 = 1;

fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(12);
    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(7);
}

pub fn keystream_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; KEYSTREAM_BLOCK_SIZE] {
    let mut input = [0u32; 16];
    input[..4].copy_from_slice(&EXPAND_32_BYTE_K);
    for i in 0..8 {
        input[4 + i] = load_u32_le(&key[4 * i..]);
    }
    input[12] = counter;
    for i in 0..3 {
        input[13 + i] = load_u32_le(&nonce[4 * i..]);
    }
    let mut state = input;
    for _ in 0..10 {
        quarter_round(&mut state, 0, 4, 8, 12);
        quarter_round(&mut state, 1, 5, 9, 13);
        quarter_round(&mut state, 2, 6, 10, 14);
        quarter_round(&mut state, 3, 7, 11, 15);
        quarter_round(&mut state, 0, 5, 10, 15);
        quarter_round(&mut state, 1, 6, 11, 12);
        quarter_round(&mut state, 2, 7, 8, 13);
        quarter_round(&mut state, 3, 4, 9, 14);
    }
    let mut block = [0u8; KEYSTREAM_BLOCK_SIZE];
    for i in 0..16 {
        block[4 * i..4 * i + 4].copy_from_slice(&state[i].wrapping_add(input[i]).to_le_bytes());
    }
    block
}

pub fn apply_keystream(key: &[u8; 32], first_counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut counter = first_counter;
    for chunk in data.chunks_mut(KEYSTREAM_BLOCK_SIZE) {
        let keystream = keystream_block(key, counter, nonce);
        for (byte, key_byte) in chunk.iter_mut().zip(keystream.iter()) {
            *byte ^= key_byte;
        }
        counter = counter.wrapping_add(1);
    }
}

const LOW_42_BITS: u64 = (1 << 42) - 1;
const LOW_44_BITS: u64 = (1 << 44) - 1;

pub struct Poly1305 {
    r: [u64; 3],
    s: [u64; 2],
    accumulator: [u64; 3],
    buffer: BlockBuffer<16>,
}

fn clamp_r(low: u64, high: u64) -> [u64; 3] {
    [low & 0xffc0fffffff, ((low >> 44) | (high << 20)) & 0xfffffc0ffff, (high >> 24) & 0x00ffffffc0f]
}

fn absorb_block(accumulator: &mut [u64; 3], r: &[u64; 3], block: &[u8], top_bit: u64) {
    let low = load_u64_le(&block[0..8]);
    let high = load_u64_le(&block[8..16]);
    let [r0, r1, r2] = *r;
    let s1 = r1.wrapping_mul(5 << 2);
    let s2 = r2.wrapping_mul(5 << 2);
    let h0 = accumulator[0].wrapping_add(low & LOW_44_BITS);
    let h1 = accumulator[1].wrapping_add(((low >> 44) | (high << 20)) & LOW_44_BITS);
    let h2 = accumulator[2].wrapping_add(((high >> 24) & LOW_42_BITS) | (top_bit << 40));
    let wide = |a: u64, b: u64| (a as u128).wrapping_mul(b as u128);
    let d0 = wide(h0, r0).wrapping_add(wide(h1, s2)).wrapping_add(wide(h2, s1));
    let d1 = wide(h0, r1).wrapping_add(wide(h1, r0)).wrapping_add(wide(h2, s2));
    let d2 = wide(h0, r2).wrapping_add(wide(h1, r1)).wrapping_add(wide(h2, r0));
    let mut carry = (d0 >> 44) as u64;
    let mut h0 = (d0 as u64) & LOW_44_BITS;
    let d1 = d1.wrapping_add(carry as u128);
    carry = (d1 >> 44) as u64;
    let mut h1 = (d1 as u64) & LOW_44_BITS;
    let d2 = d2.wrapping_add(carry as u128);
    carry = (d2 >> 42) as u64;
    let h2 = (d2 as u64) & LOW_42_BITS;
    h0 = h0.wrapping_add(carry.wrapping_mul(5));
    carry = h0 >> 44;
    h0 &= LOW_44_BITS;
    h1 = h1.wrapping_add(carry);
    *accumulator = [h0, h1, h2];
}

fn propagate_carries(accumulator: [u64; 3]) -> [u64; 3] {
    let [mut h0, mut h1, mut h2] = accumulator;
    let mut carry = h1 >> 44;
    h1 &= LOW_44_BITS;
    h2 = h2.wrapping_add(carry);
    carry = h2 >> 42;
    h2 &= LOW_42_BITS;
    h0 = h0.wrapping_add(carry.wrapping_mul(5));
    carry = h0 >> 44;
    h0 &= LOW_44_BITS;
    h1 = h1.wrapping_add(carry);
    [h0, h1, h2]
}

fn reduce_below_prime(accumulator: [u64; 3]) -> [u64; 3] {
    let [h0, h1, h2] = accumulator;
    let mut g0 = h0.wrapping_add(5);
    let mut carry = g0 >> 44;
    g0 &= LOW_44_BITS;
    let mut g1 = h1.wrapping_add(carry);
    carry = g1 >> 44;
    g1 &= LOW_44_BITS;
    let g2 = h2.wrapping_add(carry).wrapping_sub(1 << 42);
    let keep_reduced = (g2 >> 63).wrapping_sub(1);
    let g2 = g2 & LOW_42_BITS;
    [
        (h0 & !keep_reduced) | (g0 & keep_reduced),
        (h1 & !keep_reduced) | (g1 & keep_reduced),
        (h2 & !keep_reduced) | (g2 & keep_reduced),
    ]
}

impl Poly1305 {
    pub fn new(key: &[u8; 32]) -> Poly1305 {
        Poly1305 {
            r: clamp_r(load_u64_le(&key[0..8]), load_u64_le(&key[8..16])),
            s: [load_u64_le(&key[16..24]), load_u64_le(&key[24..32])],
            accumulator: [0; 3],
            buffer: BlockBuffer::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        let accumulator = &mut self.accumulator;
        let r = &self.r;
        self.buffer.absorb(data, |block| absorb_block(accumulator, r, block, 1));
    }

    pub fn finish(mut self) -> [u8; TAG_SIZE] {
        let pending = self.buffer.pending();
        if !pending.is_empty() {
            let mut last = [0u8; 16];
            last[..pending.len()].copy_from_slice(pending);
            last[pending.len()] = 1;
            absorb_block(&mut self.accumulator, &self.r, &last, 0);
        }
        let [h0, h1, h2] = reduce_below_prime(propagate_carries(propagate_carries(self.accumulator)));
        let [s0, s1] = self.s;
        let low = h0 | (h1 << 44);
        let high = (h1 >> 20) | (h2 << 24);
        let (low, carry) = low.overflowing_add(s0);
        let high = high.wrapping_add(s1).wrapping_add(carry as u64);
        let mut tag = [0u8; TAG_SIZE];
        tag[..8].copy_from_slice(&low.to_le_bytes());
        tag[8..].copy_from_slice(&high.to_le_bytes());
        tag
    }
}

fn pad_to_block(mac: &mut Poly1305, length: usize) {
    if length % 16 != 0 {
        mac.update(&[0u8; 16][..16 - length % 16]);
    }
}

fn aead_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; TAG_SIZE] {
    let block = keystream_block(key, 0, nonce);
    let mut one_time_key = [0u8; 32];
    one_time_key.copy_from_slice(&block[..32]);
    let mut mac = Poly1305::new(&one_time_key);
    mac.update(aad);
    pad_to_block(&mut mac, aad.len());
    mac.update(ciphertext);
    pad_to_block(&mut mac, ciphertext.len());
    mac.update(&(aad.len() as u64).to_le_bytes());
    mac.update(&(ciphertext.len() as u64).to_le_bytes());
    mac.finish()
}

pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut sealed = plaintext.to_vec();
    apply_keystream(key, FIRST_PAYLOAD_BLOCK, nonce, &mut sealed);
    let tag = aead_tag(key, nonce, aad, &sealed);
    sealed.extend_from_slice(&tag);
    sealed
}

pub fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < TAG_SIZE {
        return None;
    }
    let (ciphertext, tag) = sealed.split_at(sealed.len() - TAG_SIZE);
    if !constant_time::equal(&aead_tag(key, nonce, aad, ciphertext), tag) {
        return None;
    }
    let mut plaintext = ciphertext.to_vec();
    apply_keystream(key, FIRST_PAYLOAD_BLOCK, nonce, &mut plaintext);
    Some(plaintext)
}
