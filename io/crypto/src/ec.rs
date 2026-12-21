//! The NIST curves P-256 and P-384 (y² = x³ - 3x + b): ECDH, ECDSA verification for both, and
//! ECDSA signing on P-256 with RFC 6979's deterministic nonces.
//!
//! Constant time: coordinates are in Montgomery form under `bignum::Modulus`, whose operations
//! have no branch on values. Points are projective, and added by Renes, Costello and Batina's
//! complete formulas (2015, algorithm 4), which have no exceptional case, so the same code
//! adds, doubles, and adds the identity. A scalar multiplication uses a fixed 4-bit window and
//! reads the whole table by mask for each window. Inversions are by Fermat's theorem, whose
//! exponent is public. So ECDH with a secret scalar and ECDSA signing are constant time.
//! RFC 6979's loop branches on whether a candidate nonce is in range, which is public and
//! almost never fails.

use crate::bignum::{self, Modulus};
use crate::hmac::Hmac;
use crate::sha2::{Digest, Sha256, Sha384, Sha512};
use crate::util::{ct_eq_mask_u64, unhex};

pub struct Curve {
    pub name: &'static str,
    pub p: Modulus,
    pub n: Modulus,
    /// The field's size in bytes.
    pub bytes: usize,
    b: Vec<u64>,
    g: Point,
}

#[derive(Clone)]
pub struct Point {
    x: Vec<u64>,
    y: Vec<u64>,
    z: Vec<u64>,
}

fn limbs(hex: &str, n: usize) -> Vec<u64> {
    bignum::from_be(&unhex(hex).unwrap(), n).unwrap()
}

impl Curve {
    fn build(name: &'static str, n_limbs: usize, p: &str, n: &str, b: &str, gx: &str, gy: &str) -> Curve {
        let pm = Modulus::new(&limbs(p, n_limbs));
        let nm = Modulus::new(&limbs(n, n_limbs));
        let b = pm.to_mont(&limbs(b, n_limbs));
        let g = Point { x: pm.to_mont(&limbs(gx, n_limbs)), y: pm.to_mont(&limbs(gy, n_limbs)), z: pm.one.clone() };
        Curve { name, p: pm, n: nm, bytes: n_limbs * 8, b, g }
    }

    pub fn p256() -> &'static Curve {
        static CELL: std::sync::OnceLock<Curve> = std::sync::OnceLock::new();
        CELL.get_or_init(|| {
            Curve::build(
                "P-256",
                4,
                "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
                "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
                "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
                "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
                "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
            )
        })
    }

    pub fn p384() -> &'static Curve {
        static CELL: std::sync::OnceLock<Curve> = std::sync::OnceLock::new();
        CELL.get_or_init(|| {
            Curve::build(
                "P-384",
                6,
                "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
                "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
                "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
                "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
                "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
            )
        })
    }

    fn fmul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = vec![0; a.len()];
        self.p.mul(&mut out, a, b);
        out
    }
    fn fadd(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = vec![0; a.len()];
        self.p.add(&mut out, a, b);
        out
    }
    fn fsub(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = vec![0; a.len()];
        self.p.sub(&mut out, a, b);
        out
    }

    pub fn identity(&self) -> Point {
        let z = vec![0; self.p.limbs()];
        Point { x: z.clone(), y: self.p.one.clone(), z }
    }

    /// Complete addition, for a = -3.
    pub fn add(&self, l: &Point, r: &Point) -> Point {
        let xx = self.fmul(&l.x, &r.x);
        let yy = self.fmul(&l.y, &r.y);
        let zz = self.fmul(&l.z, &r.z);
        let xy_pairs = self.fsub(&self.fmul(&self.fadd(&l.x, &l.y), &self.fadd(&r.x, &r.y)), &self.fadd(&xx, &yy));
        let yz_pairs = self.fsub(&self.fmul(&self.fadd(&l.y, &l.z), &self.fadd(&r.y, &r.z)), &self.fadd(&yy, &zz));
        let xz_pairs = self.fsub(&self.fmul(&self.fadd(&l.x, &l.z), &self.fadd(&r.x, &r.z)), &self.fadd(&xx, &zz));
        let bzz_part = self.fsub(&xz_pairs, &self.fmul(&self.b, &zz));
        let bzz3_part = self.fadd(&self.fadd(&bzz_part, &bzz_part), &bzz_part);
        let yy_m_bzz3 = self.fsub(&yy, &bzz3_part);
        let yy_p_bzz3 = self.fadd(&yy, &bzz3_part);
        let zz3 = self.fadd(&self.fadd(&zz, &zz), &zz);
        let bxz_part = self.fsub(&self.fmul(&self.b, &xz_pairs), &self.fadd(&zz3, &xx));
        let bxz3_part = self.fadd(&self.fadd(&bxz_part, &bxz_part), &bxz_part);
        let xx3_m_zz3 = self.fsub(&self.fadd(&self.fadd(&xx, &xx), &xx), &zz3);
        Point {
            x: self.fsub(&self.fmul(&yy_p_bzz3, &xy_pairs), &self.fmul(&yz_pairs, &bxz3_part)),
            y: self.fadd(&self.fmul(&yy_p_bzz3, &yy_m_bzz3), &self.fmul(&xx3_m_zz3, &bxz3_part)),
            z: self.fadd(&self.fmul(&yy_m_bzz3, &yz_pairs), &self.fmul(&xy_pairs, &xx3_m_zz3)),
        }
    }

    fn select(&self, mask: u64, a: &Point, b: &Point) -> Point {
        let n = self.p.limbs();
        let mut out = Point { x: vec![0; n], y: vec![0; n], z: vec![0; n] };
        bignum::select(&mut out.x, mask, &a.x, &b.x);
        bignum::select(&mut out.y, mask, &a.y, &b.y);
        bignum::select(&mut out.z, mask, &a.z, &b.z);
        out
    }

    /// [k]P for a big-endian scalar of any length, in constant time for a given length.
    pub fn mul(&self, k: &[u8], p: &Point) -> Point {
        let mut table = vec![self.identity()];
        for i in 1..16 {
            let next = self.add(&table[i - 1], p);
            table.push(next);
        }
        let mut acc = self.identity();
        for &byte in k {
            for nibble in [byte >> 4, byte & 15] {
                for _ in 0..4 {
                    acc = self.add(&acc, &acc);
                }
                let mut chosen = self.identity();
                for (i, entry) in table.iter().enumerate() {
                    let mask = ct_eq_mask_u64(i as u64, nibble as u64);
                    chosen = self.select(mask, entry, &chosen);
                }
                acc = self.add(&acc, &chosen);
            }
        }
        acc
    }

    pub fn generator(&self) -> &Point {
        &self.g
    }

    /// The affine x and y, as plain (not Montgomery) limbs, or `None` for the identity.
    pub fn to_affine(&self, p: &Point) -> Option<(Vec<u64>, Vec<u64>)> {
        if bignum::zero_mask(&p.z) != 0 {
            return None;
        }
        let zi = self.p.invert_prime(&p.z);
        let x = self.p.from_mont(&self.fmul(&p.x, &zi));
        let y = self.p.from_mont(&self.fmul(&p.y, &zi));
        Some((x, y))
    }

    /// The uncompressed encoding, 04 ‖ x ‖ y.
    pub fn encode(&self, p: &Point) -> Option<Vec<u8>> {
        let (x, y) = self.to_affine(p)?;
        let mut out = vec![4u8];
        out.extend(bignum::to_be(&x, self.bytes));
        out.extend(bignum::to_be(&y, self.bytes));
        Some(out)
    }

    /// An uncompressed point, checked to lie on the curve. Compressed points and the identity
    /// are refused.
    pub fn decode(&self, bytes: &[u8]) -> Option<Point> {
        let n = self.bytes;
        if bytes.len() != 1 + 2 * n || bytes[0] != 4 {
            return None;
        }
        let x = bignum::from_be(&bytes[1..1 + n], self.p.limbs())?;
        let y = bignum::from_be(&bytes[1 + n..], self.p.limbs())?;
        if bignum::lt_mask(&x, &self.p.m) == 0 || bignum::lt_mask(&y, &self.p.m) == 0 {
            return None;
        }
        let xm = self.p.to_mont(&x);
        let ym = self.p.to_mont(&y);
        // y² = x³ - 3x + b
        let lhs = self.fmul(&ym, &ym);
        let x3 = self.fmul(&self.fmul(&xm, &xm), &xm);
        let three_x = self.fadd(&self.fadd(&xm, &xm), &xm);
        let rhs = self.fadd(&self.fsub(&x3, &three_x), &self.b);
        if bignum::eq_mask(&lhs, &rhs) == 0 {
            return None;
        }
        Some(Point { x: xm, y: ym, z: self.p.one.clone() })
    }

    /// A scalar in [1, n), as big-endian bytes of the field's length.
    fn scalar_ok(&self, k: &[u8]) -> bool {
        match bignum::from_be(k, self.n.limbs()) {
            Some(v) => bignum::zero_mask(&v) == 0 && bignum::lt_mask(&v, &self.n.m) != 0,
            None => false,
        }
    }

    /// ECDH: the shared secret, the x coordinate of [secret]peer, or `None` if the peer's point
    /// is invalid or the result is the identity.
    pub fn ecdh(&self, secret: &[u8], peer: &[u8]) -> Option<Vec<u8>> {
        let q = self.decode(peer)?;
        let r = self.mul(secret, &q);
        let (x, _) = self.to_affine(&r)?;
        Some(bignum::to_be(&x, self.bytes))
    }

    /// The public point for a private scalar, encoded uncompressed.
    pub fn public_key(&self, secret: &[u8]) -> Option<Vec<u8>> {
        if !self.scalar_ok(secret) {
            return None;
        }
        self.encode(&self.mul(secret, &self.g))
    }

    /// The hash as an integer mod n: its leftmost bits, as many as n has, then reduced.
    fn hash_scalar(&self, hash: &[u8]) -> Vec<u64> {
        let nbits = bignum::bits(&self.n.m);
        let mut e = hash.to_vec();
        if hash.len() * 8 > nbits {
            e.truncate(nbits.div_ceil(8));
            let extra = e.len() * 8 - nbits;
            if extra > 0 {
                // Shift right by `extra` bits.
                let mut carry = 0u8;
                for b in e.iter_mut() {
                    let next = *b << (8 - extra);
                    *b = (*b >> extra) | carry;
                    carry = next;
                }
            }
        }
        self.n.reduce(&e)
    }

    /// Checks an ECDSA signature (r, s) over a hash. Public inputs only.
    pub fn ecdsa_verify(&self, public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        let Some(q) = self.decode(public) else {
            return false;
        };
        let ln = self.n.limbs();
        let (Some(rv), Some(sv)) = (bignum::from_be(r, ln), bignum::from_be(s, ln)) else {
            return false;
        };
        for v in [&rv, &sv] {
            if bignum::zero_mask(v) != 0 || bignum::lt_mask(v, &self.n.m) == 0 {
                return false;
            }
        }
        let e = self.hash_scalar(hash);
        let n = &self.n;
        let s_inv = n.invert_prime(&n.to_mont(&sv)); // Montgomery form of s⁻¹
        let mut u1 = vec![0; ln];
        let mut u2 = vec![0; ln];
        n.mul(&mut u1, &s_inv, &e); // e·s⁻¹, plain
        n.mul(&mut u2, &s_inv, &rv);
        let p1 = self.mul(&bignum::to_be(&u1, self.bytes), &self.g);
        let p2 = self.mul(&bignum::to_be(&u2, self.bytes), &q);
        let Some((x, _)) = self.to_affine(&self.add(&p1, &p2)) else {
            return false;
        };
        // x mod n: x < p, and p < 2n for both curves, so one subtraction does.
        let mut xr = vec![0; ln];
        let borrow = bignum::sub(&mut xr, &x, &n.m);
        let xn = if borrow == 1 { x } else { xr };
        xn == rv
    }

    /// ECDSA over a hash, with RFC 6979's nonce from HMAC with `D`. Returns (r, s), each
    /// `bytes` long. The private scalar must be in [1, n).
    pub fn ecdsa_sign<D: Digest>(&self, secret: &[u8], hash: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        if !self.scalar_ok(secret) || secret.len() != self.bytes {
            return None;
        }
        let n = &self.n;
        let ln = n.limbs();
        let e = self.hash_scalar(hash);
        let h1 = bignum::to_be(&e, self.bytes);
        let qlen = self.bytes;
        let mut v = vec![1u8; D::OUTPUT];
        let mut k = vec![0u8; D::OUTPUT];
        for tag in [0u8, 1] {
            let mut m = Hmac::<D>::new(&k);
            m.update(&v);
            m.update(&[tag]);
            m.update(secret);
            m.update(&h1);
            k = m.finish();
            v = Hmac::<D>::mac(&k, &v);
        }
        loop {
            let mut t = Vec::new();
            while t.len() < qlen {
                v = Hmac::<D>::mac(&k, &v);
                t.extend_from_slice(&v);
            }
            t.truncate(qlen);
            if self.scalar_ok(&t) {
                let point = self.mul(&t, &self.g);
                if let Some((x, _)) = self.to_affine(&point) {
                    let mut xr = vec![0; ln];
                    let borrow = bignum::sub(&mut xr, &x, &n.m);
                    let mut r = vec![0; ln];
                    bignum::select(&mut r, 0u64.wrapping_sub(borrow), &x, &xr);
                    if bignum::zero_mask(&r) == 0 {
                        let kv = bignum::from_be(&t, ln).unwrap();
                        let d = bignum::from_be(secret, ln).unwrap();
                        let k_inv = n.invert_prime(&n.to_mont(&kv));
                        // s = k⁻¹ (e + r d)
                        let mut rd = vec![0; ln];
                        n.mul(&mut rd, &n.to_mont(&r), &d);
                        let mut sum = vec![0; ln];
                        n.add(&mut sum, &e, &rd);
                        let mut s = vec![0; ln];
                        n.mul(&mut s, &k_inv, &sum);
                        if bignum::zero_mask(&s) == 0 {
                            return Some((bignum::to_be(&r, self.bytes), bignum::to_be(&s, self.bytes)));
                        }
                    }
                }
            }
            let mut m = Hmac::<D>::new(&k);
            m.update(&v);
            m.update(&[0]);
            k = m.finish();
            v = Hmac::<D>::mac(&k, &v);
        }
    }
}

/// A DER `Ecdsa-Sig-Value` from (r, s).
pub fn der_signature(r: &[u8], s: &[u8]) -> Vec<u8> {
    fn int(v: &[u8]) -> Vec<u8> {
        let mut i = 0;
        while i + 1 < v.len() && v[i] == 0 {
            i += 1;
        }
        let mut body = Vec::new();
        if v[i] & 0x80 != 0 {
            body.push(0);
        }
        body.extend_from_slice(&v[i..]);
        let mut out = vec![2u8, body.len() as u8];
        out.extend(body);
        out
    }
    let mut body = int(r);
    body.extend(int(s));
    let mut out = vec![0x30u8];
    if body.len() >= 128 {
        out.push(0x81);
    }
    out.push(body.len() as u8);
    out.extend(body);
    out
}

/// (r, s) from a DER `Ecdsa-Sig-Value`, strictly: minimal lengths and integers, positive, and
/// nothing after. Each comes back as `size` big-endian bytes.
pub fn parse_der_signature(sig: &[u8], size: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    fn length(input: &[u8], at: &mut usize) -> Option<usize> {
        let first = *input.get(*at)?;
        *at += 1;
        if first < 0x80 {
            return Some(first as usize);
        }
        if first == 0x81 {
            let l = *input.get(*at)?;
            *at += 1;
            if l < 0x80 {
                return None;
            }
            return Some(l as usize);
        }
        None
    }
    fn integer(input: &[u8], at: &mut usize, size: usize) -> Option<Vec<u8>> {
        if *input.get(*at)? != 2 {
            return None;
        }
        *at += 1;
        let l = length(input, at)?;
        let end = at.checked_add(l)?;
        let body = input.get(*at..end)?;
        *at = end;
        if body.is_empty() || body[0] & 0x80 != 0 {
            return None;
        }
        if body.len() > 1 && body[0] == 0 && body[1] & 0x80 == 0 {
            return None;
        }
        let trimmed = if body[0] == 0 { &body[1..] } else { body };
        if trimmed.len() > size {
            return None;
        }
        let mut out = vec![0u8; size - trimmed.len()];
        out.extend_from_slice(trimmed);
        Some(out)
    }
    let mut at = 0;
    if *sig.get(0)? != 0x30 {
        return None;
    }
    at += 1;
    let l = length(sig, &mut at)?;
    if at + l != sig.len() {
        return None;
    }
    let r = integer(sig, &mut at, size)?;
    let s = integer(sig, &mut at, size)?;
    if at != sig.len() {
        return None;
    }
    Some((r, s))
}

/// Which hash an ECDSA or RSA signature scheme uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => Sha256::digest(data),
            Hash::Sha384 => Sha384::digest(data),
            Hash::Sha512 => Sha512::digest(data),
        }
    }
    pub fn len(self) -> usize {
        match self {
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }
}

/// Checks a DER ECDSA signature on a message.
pub fn ecdsa_verify_der(curve: &Curve, hash: Hash, public: &[u8], message: &[u8], sig: &[u8]) -> bool {
    let Some((r, s)) = parse_der_signature(sig, curve.bytes) else {
        return false;
    };
    curve.ecdsa_verify(public, &hash.digest(message), &r, &s)
}

/// An ECDSA P-256 private key.
#[derive(Clone)]
pub struct P256Key {
    secret: Vec<u8>,
    pub public: Vec<u8>,
}

impl P256Key {
    pub fn from_secret(secret: &[u8]) -> Option<P256Key> {
        let c = Curve::p256();
        if secret.len() != 32 {
            return None;
        }
        let public = c.public_key(secret)?;
        Some(P256Key { secret: secret.to_vec(), public })
    }

    /// The DER signature of `message` hashed with SHA-256.
    pub fn sign_sha256(&self, message: &[u8]) -> Vec<u8> {
        let (r, s) = Curve::p256().ecdsa_sign::<Sha256>(&self.secret, &Sha256::digest(message)).unwrap();
        der_signature(&r, &s)
    }
}
