//! X25519 (RFC 7748) and Ed25519 (RFC 8032), over the field of 2²⁵⁵ - 19.
//!
//! Constant time: a field element is five 51-bit limbs, multiplied as 128-bit products and
//! carried with shifts and masks. X25519 is the Montgomery ladder, swapping by mask. Ed25519
//! signing multiplies the base by a secret scalar with a fixed 4-bit window, reading every
//! entry of the table and keeping one by mask. Its scalars mod L use `bignum`, which is
//! constant time too. Verification works on public values only.

use crate::bignum::{self, Modulus};
use crate::sha2::{sha512, Digest, Sha512};

const MASK: u64 = (1 << 51) - 1;

#[derive(Clone, Copy, Debug)]
pub struct Fe(pub [u64; 5]);

impl Fe {
    pub const ZERO: Fe = Fe([0; 5]);
    pub const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    pub fn from_bytes(b: &[u8; 32]) -> Fe {
        let load = |i: usize| {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[i..i + 8]);
            u64::from_le_bytes(a)
        };
        Fe([
            load(0) & MASK,
            (load(6) >> 3) & MASK,
            (load(12) >> 6) & MASK,
            (load(19) >> 1) & MASK,
            (load(24) >> 12) & MASK,
        ])
    }

    fn weak(mut l: [u64; 5]) -> Fe {
        let c0 = l[0] >> 51;
        let c1 = l[1] >> 51;
        let c2 = l[2] >> 51;
        let c3 = l[3] >> 51;
        let c4 = l[4] >> 51;
        l[0] &= MASK;
        l[1] &= MASK;
        l[2] &= MASK;
        l[3] &= MASK;
        l[4] &= MASK;
        l[0] = l[0].wrapping_add(c4.wrapping_mul(19));
        l[1] = l[1].wrapping_add(c0);
        l[2] = l[2].wrapping_add(c1);
        l[3] = l[3].wrapping_add(c2);
        l[4] = l[4].wrapping_add(c3);
        Fe(l)
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        let mut l = Fe::weak(self.0).0;
        // q is 1 if the value is at least p, by carrying 19 through.
        let mut q = (l[0].wrapping_add(19)) >> 51;
        q = (l[1].wrapping_add(q)) >> 51;
        q = (l[2].wrapping_add(q)) >> 51;
        q = (l[3].wrapping_add(q)) >> 51;
        q = (l[4].wrapping_add(q)) >> 51;
        l[0] = l[0].wrapping_add(19u64.wrapping_mul(q));
        l[1] = l[1].wrapping_add(l[0] >> 51);
        l[0] &= MASK;
        l[2] = l[2].wrapping_add(l[1] >> 51);
        l[1] &= MASK;
        l[3] = l[3].wrapping_add(l[2] >> 51);
        l[2] &= MASK;
        l[4] = l[4].wrapping_add(l[3] >> 51);
        l[3] &= MASK;
        l[4] &= MASK;
        let mut s = [0u8; 32];
        let words = [
            l[0] | (l[1] << 51),
            (l[1] >> 13) | (l[2] << 38),
            (l[2] >> 26) | (l[3] << 25),
            (l[3] >> 39) | (l[4] << 12),
        ];
        for i in 0..4 {
            s[8 * i..8 * i + 8].copy_from_slice(&words[i].to_le_bytes());
        }
        s
    }

    pub fn add(&self, b: &Fe) -> Fe {
        let mut l = [0u64; 5];
        for i in 0..5 {
            l[i] = self.0[i].wrapping_add(b.0[i]);
        }
        Fe::weak(l)
    }

    pub fn sub(&self, b: &Fe) -> Fe {
        // Add 16p first, so that no limb goes below zero.
        let p16 = [36028797018963664u64, 36028797018963952, 36028797018963952, 36028797018963952, 36028797018963952];
        let mut l = [0u64; 5];
        for i in 0..5 {
            l[i] = self.0[i].wrapping_add(p16[i]).wrapping_sub(b.0[i]);
        }
        Fe::weak(l)
    }

    pub fn neg(&self) -> Fe {
        Fe::ZERO.sub(self)
    }

    pub fn mul(&self, b: &Fe) -> Fe {
        let a = &self.0;
        let b = &b.0;
        let m = |x: u64, y: u64| (x as u128).wrapping_mul(y as u128);
        let b1 = b[1].wrapping_mul(19);
        let b2 = b[2].wrapping_mul(19);
        let b3 = b[3].wrapping_mul(19);
        let b4 = b[4].wrapping_mul(19);
        let c0 = m(a[0], b[0]).wrapping_add(m(a[4], b1)).wrapping_add(m(a[3], b2)).wrapping_add(m(a[2], b3)).wrapping_add(m(a[1], b4));
        let c1 = m(a[1], b[0]).wrapping_add(m(a[0], b[1])).wrapping_add(m(a[4], b2)).wrapping_add(m(a[3], b3)).wrapping_add(m(a[2], b4));
        let c2 = m(a[2], b[0]).wrapping_add(m(a[1], b[1])).wrapping_add(m(a[0], b[2])).wrapping_add(m(a[4], b3)).wrapping_add(m(a[3], b4));
        let c3 = m(a[3], b[0]).wrapping_add(m(a[2], b[1])).wrapping_add(m(a[1], b[2])).wrapping_add(m(a[0], b[3])).wrapping_add(m(a[4], b4));
        let c4 = m(a[4], b[0]).wrapping_add(m(a[3], b[1])).wrapping_add(m(a[2], b[2])).wrapping_add(m(a[1], b[3])).wrapping_add(m(a[0], b[4]));
        Fe::carry([c0, c1, c2, c3, c4])
    }

    fn carry(c: [u128; 5]) -> Fe {
        let mut out = [0u64; 5];
        let c1 = c[1].wrapping_add(c[0] >> 51);
        out[0] = (c[0] as u64) & MASK;
        let c2 = c[2].wrapping_add(c1 >> 51);
        out[1] = (c1 as u64) & MASK;
        let c3 = c[3].wrapping_add(c2 >> 51);
        out[2] = (c2 as u64) & MASK;
        let c4 = c[4].wrapping_add(c3 >> 51);
        out[3] = (c3 as u64) & MASK;
        let carry = (c4 >> 51) as u64;
        out[4] = (c4 as u64) & MASK;
        out[0] = out[0].wrapping_add(carry.wrapping_mul(19));
        out[1] = out[1].wrapping_add(out[0] >> 51);
        out[0] &= MASK;
        Fe(out)
    }

    pub fn square(&self) -> Fe {
        self.mul(self)
    }

    fn pow2k(&self, k: usize) -> Fe {
        let mut x = *self;
        for _ in 0..k {
            x = x.square();
        }
        x
    }

    /// self^(2^250 - 1) and self^11, the common start of inversion and square roots.
    fn pow22501(&self) -> (Fe, Fe) {
        let t0 = self.square();
        let t1 = t0.square().square();
        let t2 = self.mul(&t1);
        let t3 = t0.mul(&t2);
        let t4 = t3.square();
        let t5 = t2.mul(&t4);
        let t6 = t5.pow2k(5);
        let t7 = t6.mul(&t5);
        let t8 = t7.pow2k(10);
        let t9 = t8.mul(&t7);
        let t10 = t9.pow2k(20);
        let t11 = t10.mul(&t9);
        let t12 = t11.pow2k(10);
        let t13 = t12.mul(&t7);
        let t14 = t13.pow2k(50);
        let t15 = t14.mul(&t13);
        let t16 = t15.pow2k(100);
        let t17 = t16.mul(&t15);
        let t18 = t17.pow2k(50);
        let t19 = t18.mul(&t13);
        (t19, t3)
    }

    /// self^(p - 2), which is 1/self, or 0 for 0.
    pub fn invert(&self) -> Fe {
        let (t19, t3) = self.pow22501();
        let t20 = t19.pow2k(5);
        t20.mul(&t3)
    }

    /// self^((p - 5) / 8).
    fn pow_p58(&self) -> Fe {
        let (t19, _) = self.pow22501();
        let t20 = t19.pow2k(2);
        self.mul(&t20)
    }

    pub fn is_zero(&self) -> bool {
        let b = self.to_bytes();
        let mut acc = 0u8;
        for x in b {
            acc |= x;
        }
        acc == 0
    }

    pub fn is_negative(&self) -> u8 {
        self.to_bytes()[0] & 1
    }

    pub fn equals(&self, other: &Fe) -> bool {
        crate::util::ct_eq(&self.to_bytes(), &other.to_bytes())
    }

    /// Swaps `a` and `b` if `swap` is 1, by mask.
    pub fn cswap(a: &mut Fe, b: &mut Fe, swap: u64) {
        let mask = 0u64.wrapping_sub(swap);
        for i in 0..5 {
            let t = mask & (a.0[i] ^ b.0[i]);
            a.0[i] ^= t;
            b.0[i] ^= t;
        }
    }

    /// `a` if `choose` is all ones, else `b`.
    pub fn select(mask: u64, a: &Fe, b: &Fe) -> Fe {
        let mut out = [0u64; 5];
        for i in 0..5 {
            out[i] = (a.0[i] & mask) | (b.0[i] & !mask);
        }
        Fe(out)
    }

    fn small(n: u64) -> Fe {
        Fe([n, 0, 0, 0, 0])
    }
}

/// X25519(k, u): `scalar` is clamped as RFC 7748 asks, and `u`'s top bit is ignored.
pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = Fe::from_bytes(u);
    let mut x2 = Fe::ONE;
    let mut z2 = Fe::ZERO;
    let mut x3 = x1;
    let mut z3 = Fe::ONE;
    let mut swap = 0u64;
    let a24 = Fe::small(121665);
    for t in (0..255).rev() {
        let bit = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= bit;
        Fe::cswap(&mut x2, &mut x3, swap);
        Fe::cswap(&mut z2, &mut z3, swap);
        swap = bit;
        let a = x2.add(&z2);
        let aa = a.square();
        let b = x2.sub(&z2);
        let bb = b.square();
        let e = aa.sub(&bb);
        let c = x3.add(&z3);
        let d = x3.sub(&z3);
        let da = d.mul(&a);
        let cb = c.mul(&b);
        x3 = da.add(&cb).square();
        z3 = x1.mul(&da.sub(&cb).square());
        x2 = aa.mul(&bb);
        z2 = e.mul(&aa.add(&a24.mul(&e)));
    }
    Fe::cswap(&mut x2, &mut x3, swap);
    Fe::cswap(&mut z2, &mut z3, swap);
    x2.mul(&z2.invert()).to_bytes()
}

/// The public key for an X25519 private key.
pub fn x25519_base(scalar: &[u8; 32]) -> [u8; 32] {
    let mut nine = [0u8; 32];
    nine[0] = 9;
    x25519(scalar, &nine)
}

// ---- Ed25519

#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

struct Constants {
    d2: Fe,
    d: Fe,
    sqrt_m1: Fe,
    base: Point,
    l: Modulus,
}

fn constants() -> &'static Constants {
    static CELL: std::sync::OnceLock<Constants> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        let d = Fe::small(121665).neg().mul(&Fe::small(121666).invert());
        // sqrt(-1) = 2^((p - 1) / 4).
        let mut e = [0xffu8; 32];
        // (p - 1) / 4 = 2^253 - 5, little-endian.
        e[0] = 0xfb;
        e[31] = 0x1f;
        let sqrt_m1 = pow_bytes(&Fe::small(2), &e);
        let mut l_bytes = [0u8; 32];
        l_bytes.copy_from_slice(&crate::util::unhex("1000000000000000000000000000000014def9dea2f79cd65812631a5cf5d3ed").unwrap());
        let l = Modulus::new(&bignum::from_be(&l_bytes, 4).unwrap());
        let mut c = Constants { d2: d.add(&d), d, sqrt_m1, base: identity(), l };
        let mut b = [0x66u8; 32];
        b[0] = 0x58;
        c.base = decode_with(&c, &b).unwrap();
        c
    })
}

/// x^e for a little-endian exponent (public).
fn pow_bytes(x: &Fe, e: &[u8; 32]) -> Fe {
    let mut acc = Fe::ONE;
    for i in (0..256).rev() {
        acc = acc.square();
        if (e[i / 8] >> (i % 8)) & 1 == 1 {
            acc = acc.mul(x);
        }
    }
    acc
}

fn identity() -> Point {
    Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO }
}

fn add(p: &Point, q: &Point, d2: &Fe) -> Point {
    let a = p.y.sub(&p.x).mul(&q.y.sub(&q.x));
    let b = p.y.add(&p.x).mul(&q.y.add(&q.x));
    let c = p.t.mul(d2).mul(&q.t);
    let d = p.z.add(&p.z).mul(&q.z);
    let e = b.sub(&a);
    let f = d.sub(&c);
    let g = d.add(&c);
    let h = b.add(&a);
    Point { x: e.mul(&f), y: g.mul(&h), t: e.mul(&h), z: f.mul(&g) }
}

fn negate(p: &Point) -> Point {
    Point { x: p.x.neg(), y: p.y, z: p.z, t: p.t.neg() }
}

fn select_point(mask: u64, a: &Point, b: &Point) -> Point {
    Point { x: Fe::select(mask, &a.x, &b.x), y: Fe::select(mask, &a.y, &b.y), z: Fe::select(mask, &a.z, &b.z), t: Fe::select(mask, &a.t, &b.t) }
}

/// [k]P for a little-endian 32-byte scalar, in constant time: a fixed 4-bit window, and a scan
/// of the whole table for each window.
fn scalar_mul(k: &[u8; 32], p: &Point, d2: &Fe) -> Point {
    let mut table = [identity(); 16];
    for i in 1..16 {
        table[i] = add(&table[i - 1], p, d2);
    }
    let mut acc = identity();
    for w in (0..64).rev() {
        for _ in 0..4 {
            acc = add(&acc, &acc, d2);
        }
        let nibble = ((k[w / 2] >> (4 * (w % 2))) & 15) as u64;
        let mut chosen = identity();
        for (i, entry) in table.iter().enumerate() {
            let mask = crate::util::ct_eq_mask_u64(i as u64, nibble);
            chosen = select_point(mask, entry, &chosen);
        }
        acc = add(&acc, &chosen, d2);
    }
    acc
}

fn encode(p: &Point) -> [u8; 32] {
    let zi = p.z.invert();
    let x = p.x.mul(&zi);
    let y = p.y.mul(&zi);
    let mut s = y.to_bytes();
    s[31] |= x.is_negative() << 7;
    s
}

fn decode_with(c: &Constants, s: &[u8; 32]) -> Option<Point> {
    let sign = s[31] >> 7;
    let mut yb = *s;
    yb[31] &= 127;
    let y = Fe::from_bytes(&yb);
    // Refuse a y that isn't reduced.
    if y.to_bytes() != yb {
        return None;
    }
    let yy = y.square();
    let u = yy.sub(&Fe::ONE);
    let v = c.d.mul(&yy).add(&Fe::ONE);
    let v3 = v.square().mul(&v);
    let v7 = v3.square().mul(&v);
    let mut x = u.mul(&v3).mul(&u.mul(&v7).pow_p58());
    let vxx = v.mul(&x.square());
    if !vxx.equals(&u) {
        if vxx.equals(&u.neg()) {
            x = x.mul(&c.sqrt_m1);
        } else {
            return None;
        }
    }
    if x.is_zero() && sign == 1 {
        return None;
    }
    if x.is_negative() != sign {
        x = x.neg();
    }
    Some(Point { x, y, z: Fe::ONE, t: x.mul(&y) })
}

/// A 64-byte hash, little-endian, reduced mod L, as 32 little-endian bytes.
fn reduce_l(c: &Constants, h: &[u8]) -> [u8; 32] {
    let mut be: Vec<u8> = h.to_vec();
    be.reverse();
    let r = c.l.reduce(&be);
    let mut out = [0u8; 32];
    let mut b = bignum::to_be(&r, 32);
    b.reverse();
    out.copy_from_slice(&b);
    out
}

/// An Ed25519 key pair from its 32-byte seed.
#[derive(Clone)]
pub struct Ed25519Key {
    scalar: [u8; 32],
    prefix: [u8; 32],
    pub public: [u8; 32],
}

impl Ed25519Key {
    pub fn from_seed(seed: &[u8; 32]) -> Ed25519Key {
        let c = constants();
        let h = sha512(seed);
        let mut a = [0u8; 32];
        a.copy_from_slice(&h[..32]);
        a[0] &= 248;
        a[31] &= 127;
        a[31] |= 64;
        let mut prefix = [0u8; 32];
        prefix.copy_from_slice(&h[32..]);
        let public = encode(&scalar_mul(&a, &c.base, &c.d2));
        // Keep a mod L, which gives the same point and fits the scalar arithmetic.
        let scalar = reduce_l(c, &a);
        Ed25519Key { scalar, prefix, public }
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        let c = constants();
        let mut h = Sha512::new();
        h.update(&self.prefix);
        h.update(message);
        let r = reduce_l(c, &h.finish());
        let big_r = encode(&scalar_mul(&r, &c.base, &c.d2));
        let mut h = Sha512::new();
        h.update(&big_r);
        h.update(&self.public);
        h.update(message);
        let k = reduce_l(c, &h.finish());
        // S = r + k·a mod L.
        let le = |x: &[u8; 32]| {
            let mut b = x.to_vec();
            b.reverse();
            bignum::from_be(&b, 4).unwrap()
        };
        let km = c.l.to_mont(&le(&k));
        let mut ka = vec![0u64; 4];
        c.l.mul(&mut ka, &km, &le(&self.scalar));
        let mut s = vec![0u64; 4];
        c.l.add(&mut s, &ka, &le(&r));
        let mut sb = bignum::to_be(&s, 32);
        sb.reverse();
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(&big_r);
        sig[32..].copy_from_slice(&sb);
        sig
    }
}

/// Whether `signature` is `public`'s on `message`, as RFC 8032 checks it: S below L, A and R
/// canonical points, and [S]B = R + [k]A.
pub fn ed25519_verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if public.len() != 32 || signature.len() != 64 {
        return false;
    }
    let c = constants();
    let mut pk = [0u8; 32];
    pk.copy_from_slice(public);
    let Some(a) = decode_with(c, &pk) else {
        return false;
    };
    let mut s = [0u8; 32];
    s.copy_from_slice(&signature[32..]);
    let mut s_be = s.to_vec();
    s_be.reverse();
    let s_limbs = bignum::from_be(&s_be, 4).unwrap();
    if bignum::lt_mask(&s_limbs, &c.l.m) == 0 {
        return false;
    }
    let mut rb = [0u8; 32];
    rb.copy_from_slice(&signature[..32]);
    if decode_with(c, &rb).is_none() {
        return false;
    }
    let mut h = Sha512::new();
    h.update(&rb);
    h.update(&pk);
    h.update(message);
    let k = reduce_l(c, &h.finish());
    let sb = scalar_mul(&s, &c.base, &c.d2);
    let ka = scalar_mul(&k, &negate(&a), &c.d2);
    let check = add(&sb, &ka, &c.d2);
    encode(&check) == rb
}
