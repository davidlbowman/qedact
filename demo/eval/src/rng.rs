//! A small deterministic generator, SplitMix64, so the corpus is a pure function of its seed.

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`, or 0 if `n` is 0.
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        self.next() % n
    }

    /// A number in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }

    /// True `percent` times in 100.
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    /// `n` decimal digits, leading zeros allowed.
    pub fn digits(&mut self, n: usize) -> String {
        let mut s = String::new();
        for _ in 0..n {
            s.push((b'0' + self.below(10) as u8) as char);
        }
        s
    }

    /// `n` decimal digits, the first not zero.
    pub fn number(&mut self, n: usize) -> String {
        let mut s = String::new();
        s.push((b'1' + self.below(9) as u8) as char);
        s.push_str(&self.digits(n - 1));
        s
    }

    pub fn letters(&mut self, n: usize) -> String {
        let mut s = String::new();
        for _ in 0..n {
            s.push((b'A' + self.below(26) as u8) as char);
        }
        s
    }

    pub fn hex(&mut self, n: usize) -> String {
        let hex = b"0123456789abcdef";
        let mut s = String::new();
        for _ in 0..n {
            s.push(hex[self.below(16) as usize] as char);
        }
        s
    }
}

/// A seed for one part of a run, so that one part's draws don't shift another's.
pub fn mix(a: u64, b: u64) -> u64 {
    let mut r = Rng::new(a ^ b.wrapping_mul(0xD6E8_FEB8_6659_FD93));
    r.next()
}
