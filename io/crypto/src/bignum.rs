//! Arithmetic modulo an odd number, on 64-bit limbs, least significant first.
//!
//! Constant time: every operation takes a time that depends only on the number of limbs, which
//! is public. Carries and borrows are computed with 128-bit additions, and every choice is a
//! mask (`select`), never a branch. A modular reduction ends by subtracting the modulus and
//! keeping the result by mask. So these serve secret values: ECDH and ECDSA scalars, and
//! Ed25519's scalars mod L. Only `pow`'s exponent is assumed public; it serves inversion by
//! Fermat's theorem (exponent p - 2) and RSA's public exponent.

/// The most limbs any modulus has: 8192 bits.
pub const MAX_LIMBS: usize = 128;

/// a + b + carry, as (low limb, carry out).
#[inline]
fn adc(a: u64, b: u64, carry: u64) -> (u64, u64) {
    let s = (a as u128).wrapping_add(b as u128).wrapping_add(carry as u128);
    (s as u64, (s >> 64) as u64)
}

/// a - b - borrow, as (low limb, borrow out of 0 or 1).
#[inline]
fn sbb(a: u64, b: u64, borrow: u64) -> (u64, u64) {
    let d = (a as u128).wrapping_sub(b as u128).wrapping_sub(borrow as u128);
    (d as u64, ((d >> 64) as u64) & 1)
}

/// a * b + c + d, as (low, high). Never overflows 128 bits.
#[inline]
fn mac(a: u64, b: u64, c: u64, d: u64) -> (u64, u64) {
    let t = (a as u128).wrapping_mul(b as u128).wrapping_add(c as u128).wrapping_add(d as u128);
    (t as u64, (t >> 64) as u64)
}

/// out = a + b; returns the carry.
pub fn add(out: &mut [u64], a: &[u64], b: &[u64]) -> u64 {
    let mut c = 0;
    for i in 0..out.len() {
        let (s, k) = adc(a[i], b[i], c);
        out[i] = s;
        c = k;
    }
    c
}

/// out = a - b; returns the borrow.
pub fn sub(out: &mut [u64], a: &[u64], b: &[u64]) -> u64 {
    let mut c = 0;
    for i in 0..out.len() {
        let (s, k) = sbb(a[i], b[i], c);
        out[i] = s;
        c = k;
    }
    c
}

/// out = a where `mask` is all ones, b where it is zero.
pub fn select(out: &mut [u64], mask: u64, a: &[u64], b: &[u64]) {
    for i in 0..out.len() {
        out[i] = (a[i] & mask) | (b[i] & !mask);
    }
}

/// All ones if a < b, else zero.
pub fn lt_mask(a: &[u64], b: &[u64]) -> u64 {
    let mut c = 0;
    for i in 0..a.len() {
        let (_, k) = sbb(a[i], b[i], c);
        c = k;
    }
    0u64.wrapping_sub(c)
}

/// All ones if every limb is zero, else zero.
pub fn zero_mask(a: &[u64]) -> u64 {
    let mut acc = 0;
    for &x in a {
        acc |= x;
    }
    ((acc | acc.wrapping_neg()) >> 63).wrapping_sub(1)
}

/// All ones if a == b.
pub fn eq_mask(a: &[u64], b: &[u64]) -> u64 {
    let mut acc = 0;
    for i in 0..a.len() {
        acc |= a[i] ^ b[i];
    }
    ((acc | acc.wrapping_neg()) >> 63).wrapping_sub(1)
}

/// Big-endian bytes to `limbs` limbs; bytes beyond the limbs' room must be zero, or this gives
/// `None`. The branch is on the length only.
pub fn from_be(bytes: &[u8], limbs: usize) -> Option<Vec<u64>> {
    let mut out = vec![0u64; limbs];
    let n = bytes.len();
    for (k, &b) in bytes.iter().enumerate() {
        let pos = n - 1 - k; // byte position from the least significant end
        if pos / 8 >= limbs {
            if b != 0 {
                return None;
            }
            continue;
        }
        out[pos / 8] |= (b as u64) << (8 * (pos % 8));
    }
    Some(out)
}

/// The value as exactly `length` big-endian bytes, dropping higher ones.
pub fn to_be(a: &[u64], length: usize) -> Vec<u8> {
    let mut out = vec![0u8; length];
    for k in 0..length {
        let pos = length - 1 - k;
        if pos / 8 < a.len() {
            out[k] = (a[pos / 8] >> (8 * (pos % 8))) as u8;
        }
    }
    out
}

/// The number of significant bits (variable time; for public values).
pub fn bits(a: &[u64]) -> usize {
    for i in (0..a.len()).rev() {
        if a[i] != 0 {
            return 64 * i + 64 - a[i].leading_zeros() as usize;
        }
    }
    0
}

/// An odd modulus, with what Montgomery multiplication needs.
#[derive(Clone, Debug)]
pub struct Modulus {
    pub m: Vec<u64>,
    /// -m⁻¹ mod 2⁶⁴.
    n0: u64,
    /// R² mod m, where R = 2^(64·limbs).
    r2: Vec<u64>,
    /// R mod m: one, in Montgomery form.
    pub one: Vec<u64>,
}

impl Modulus {
    /// `m` must be odd and above 1.
    pub fn new(m: &[u64]) -> Modulus {
        let n = m.len();
        assert!(n >= 1 && n <= MAX_LIMBS && m[0] & 1 == 1);
        let mut inv: u64 = 1;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        let n0 = inv.wrapping_neg();
        let mut md = Modulus { m: m.to_vec(), n0, r2: vec![0; n], one: vec![0; n] };
        // R mod m: start from 2^(64n - 1) mod m... simpler: from 1, double 64n times.
        let mut x = vec![0u64; n];
        x[0] = 1;
        // 1 < m since m is odd and above 1, unless m == 1.
        for _ in 0..64 * n {
            let y = x.clone();
            md.add(&mut x, &y, &y);
        }
        md.one = x.clone();
        for _ in 0..64 * n {
            let y = x.clone();
            md.add(&mut x, &y, &y);
        }
        md.r2 = x;
        md
    }

    pub fn limbs(&self) -> usize {
        self.m.len()
    }

    /// out = a + b mod m, for a, b < m.
    pub fn add(&self, out: &mut [u64], a: &[u64], b: &[u64]) {
        if self.m.len() <= 8 {
            let mut s = [0u64; 8];
            let mut t = [0u64; 8];
            self.add_in(out, a, b, &mut s, &mut t);
        } else {
            let mut s = [0u64; MAX_LIMBS];
            let mut t = [0u64; MAX_LIMBS];
            self.add_in(out, a, b, &mut s, &mut t);
        }
    }

    fn add_in(&self, out: &mut [u64], a: &[u64], b: &[u64], s: &mut [u64], t: &mut [u64]) {
        let n = self.m.len();
        let carry = add(&mut s[..n], a, b);
        let borrow = sub(&mut t[..n], &s[..n], &self.m);
        // Keep t unless the subtraction went below zero with no carry to cover it.
        let keep_s = 0u64.wrapping_sub(borrow & (carry ^ 1));
        select(out, keep_s, &s[..n], &t[..n]);
    }

    /// out = a - b mod m, for a, b < m.
    pub fn sub(&self, out: &mut [u64], a: &[u64], b: &[u64]) {
        if self.m.len() <= 8 {
            let mut d = [0u64; 8];
            let mut masked = [0u64; 8];
            self.sub_in(out, a, b, &mut d, &mut masked);
        } else {
            let mut d = [0u64; MAX_LIMBS];
            let mut masked = [0u64; MAX_LIMBS];
            self.sub_in(out, a, b, &mut d, &mut masked);
        }
    }

    fn sub_in(&self, out: &mut [u64], a: &[u64], b: &[u64], d: &mut [u64], masked: &mut [u64]) {
        let n = self.m.len();
        let borrow = sub(&mut d[..n], a, b);
        let mask = 0u64.wrapping_sub(borrow);
        for i in 0..n {
            masked[i] = self.m[i] & mask;
        }
        add(out, &d[..n], &masked[..n]);
    }

    /// out = a · b · R⁻¹ mod m, for a, b < m (CIOS Montgomery multiplication).
    pub fn mul(&self, out: &mut [u64], a: &[u64], b: &[u64]) {
        if self.m.len() <= 8 {
            let mut t = [0u64; 10];
            let mut r = [0u64; 8];
            self.mul_in(out, a, b, &mut t, &mut r);
        } else {
            let mut t = [0u64; MAX_LIMBS + 2];
            let mut r = [0u64; MAX_LIMBS];
            self.mul_in(out, a, b, &mut t, &mut r);
        }
    }

    fn mul_in(&self, out: &mut [u64], a: &[u64], b: &[u64], t: &mut [u64], r: &mut [u64]) {
        let n = self.m.len();
        let m = &self.m;
        for i in 0..n {
            let mut c = 0;
            for j in 0..n {
                let (lo, hi) = mac(a[j], b[i], t[j], c);
                t[j] = lo;
                c = hi;
            }
            let (s, k) = adc(t[n], c, 0);
            t[n] = s;
            t[n + 1] = k;
            let q = t[0].wrapping_mul(self.n0);
            let (_, mut c) = mac(q, m[0], t[0], 0);
            for j in 1..n {
                let (lo, hi) = mac(q, m[j], t[j], c);
                t[j - 1] = lo;
                c = hi;
            }
            let (s, k) = adc(t[n], c, 0);
            t[n - 1] = s;
            t[n] = t[n + 1].wrapping_add(k);
        }
        let borrow = sub(&mut r[..n], &t[..n], m);
        // Keep t only if t < m: it borrowed and has no top limb.
        let keep_t = 0u64.wrapping_sub(borrow & (t[n] ^ 1));
        select(out, keep_t, &t[..n], &r[..n]);
    }

    pub fn to_mont(&self, a: &[u64]) -> Vec<u64> {
        let mut out = vec![0; self.m.len()];
        self.mul(&mut out, a, &self.r2);
        out
    }

    pub fn from_mont(&self, a: &[u64]) -> Vec<u64> {
        let mut one = vec![0; self.m.len()];
        one[0] = 1;
        let mut out = vec![0; self.m.len()];
        self.mul(&mut out, a, &one);
        out
    }

    /// base^exp, both in and out in Montgomery form. `exp` is big-endian and public: its bits
    /// pick the multiplications, so its time depends on it, but not on `base`.
    pub fn pow(&self, base: &[u64], exp: &[u8]) -> Vec<u64> {
        let n = self.m.len();
        let mut acc = self.one.clone();
        let mut tmp = vec![0u64; n];
        for &byte in exp {
            for bit in (0..8).rev() {
                self.mul(&mut tmp, &acc, &acc);
                if (byte >> bit) & 1 == 1 {
                    self.mul(&mut acc, &tmp, base);
                } else {
                    acc.copy_from_slice(&tmp);
                }
            }
        }
        acc
    }

    /// The inverse of a nonzero `a` (Montgomery form) modulo a prime m: a^(m - 2).
    pub fn invert_prime(&self, a: &[u64]) -> Vec<u64> {
        let mut e = self.m.clone();
        let two = {
            let mut t = vec![0u64; e.len()];
            t[0] = 2;
            t
        };
        let mut d = vec![0u64; e.len()];
        sub(&mut d, &e, &two);
        e = d;
        self.pow(a, &to_be(&e, e.len() * 8))
    }

    /// Big-endian bytes of any length, reduced modulo m, in constant time: a bit at a time,
    /// doubling and adding.
    pub fn reduce(&self, bytes: &[u8]) -> Vec<u64> {
        let n = self.m.len();
        let mut r = vec![0u64; n];
        let mut bit = vec![0u64; n];
        let mut tmp = vec![0u64; n];
        for &byte in bytes {
            for k in (0..8).rev() {
                self.add(&mut tmp, &r, &r);
                bit[0] = ((byte >> k) & 1) as u64;
                self.add(&mut r, &tmp, &bit);
            }
        }
        r
    }
}
