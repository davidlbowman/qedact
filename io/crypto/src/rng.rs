//! Randomness: the kernel's `getrandom`, stretched by a ChaCha20 generator.
//!
//! Each thread's generator is seeded with 32 bytes from `getrandom` (which blocks only until the
//! kernel's pool is first ready) and rekeys itself after every request, so a later compromise of
//! its state doesn't reveal what it gave before. It reseeds from the kernel every 1 MiB.

use crate::chacha::chacha20_block;
use std::cell::RefCell;

/// 32 bytes from the kernel. Panics if the kernel refuses, since nothing secure can go on.
pub fn os_seed() -> [u8; 32] {
    let mut seed = [0u8; 32];
    let mut filled = 0;
    let mut tries = 0;
    while filled < 32 {
        let mut chunk = [0u8; 32];
        let got = std::os::linux::getrandom(&mut chunk, 0);
        if got > 0 {
            let n = (got as usize).min(32 - filled);
            seed[filled..filled + n].copy_from_slice(&chunk[..n]);
            filled += n;
        } else {
            tries += 1;
            if tries > 1000 {
                panic!("getrandom failed");
            }
        }
    }
    seed
}

/// A ChaCha20 generator: the key stream of a key that is replaced after each request.
pub struct Drbg {
    key: [u8; 32],
    since_seed: usize,
}

impl Drbg {
    pub fn new(seed: [u8; 32]) -> Drbg {
        Drbg { key: seed, since_seed: 0 }
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        if self.since_seed > (1 << 20) {
            let fresh = os_seed();
            for i in 0..32 {
                self.key[i] ^= fresh[i];
            }
            self.since_seed = 0;
        }
        let nonce = [0u8; 12];
        let first = chacha20_block(&self.key, 0, &nonce);
        let mut counter = 1u32;
        let mut i = 0;
        while i < out.len() {
            let block = chacha20_block(&self.key, counter, &nonce);
            let n = (out.len() - i).min(64);
            out[i..i + n].copy_from_slice(&block[..n]);
            i += n;
            counter = counter.wrapping_add(1);
        }
        self.key.copy_from_slice(&first[..32]);
        self.since_seed += out.len();
    }
}

thread_local! {
    static RNG: RefCell<Option<Drbg>> = RefCell::new(None);
}

/// Fills `out` with random bytes.
pub fn fill(out: &mut [u8]) {
    RNG.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(Drbg::new(os_seed()));
        }
        slot.as_mut().unwrap().fill(out);
    });
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    fill(&mut v);
    v
}
