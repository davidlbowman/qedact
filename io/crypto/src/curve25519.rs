use crate::bignum::{self, Modulus};
use crate::constant_time;
use crate::secret::wipe;
use crate::sha2::{Digest, Sha512};
use crate::words::load_u64_le;

const LOW_51_BITS: u64 = (1 << 51) - 1;
const SIXTEEN_P: [u64; 5] = [36028797018963664, 36028797018963952, 36028797018963952, 36028797018963952, 36028797018963952];
const X25519_BASE_U: u8 = 9;
const A24: u64 = 121665;
const GROUP_ORDER_HEX: &str = "1000000000000000000000000000000014def9dea2f79cd65812631a5cf5d3ed";
const SCALAR_SIZE: usize = 32;
const SIGNATURE_SIZE: usize = 64;

type Scalar = [u8; SCALAR_SIZE];

#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldElement([u64; 5]);

impl FieldElement {
    const ZERO: FieldElement = FieldElement([0; 5]);
    const ONE: FieldElement = FieldElement([1, 0, 0, 0, 0]);

    fn from_small(value: u64) -> FieldElement {
        FieldElement([value, 0, 0, 0, 0])
    }

    fn from_bytes(bytes: &[u8; 32]) -> FieldElement {
        let load = |offset: usize| load_u64_le(&bytes[offset..]);
        FieldElement([
            load(0) & LOW_51_BITS,
            (load(6) >> 3) & LOW_51_BITS,
            (load(12) >> 6) & LOW_51_BITS,
            (load(19) >> 1) & LOW_51_BITS,
            (load(24) >> 12) & LOW_51_BITS,
        ])
    }

    fn reduce_weakly(mut l: [u64; 5]) -> FieldElement {
        let c0 = l[0] >> 51;
        let c1 = l[1] >> 51;
        let c2 = l[2] >> 51;
        let c3 = l[3] >> 51;
        let c4 = l[4] >> 51;
        l[0] &= LOW_51_BITS;
        l[1] &= LOW_51_BITS;
        l[2] &= LOW_51_BITS;
        l[3] &= LOW_51_BITS;
        l[4] &= LOW_51_BITS;
        l[0] = l[0].wrapping_add(c4.wrapping_mul(19));
        l[1] = l[1].wrapping_add(c0);
        l[2] = l[2].wrapping_add(c1);
        l[3] = l[3].wrapping_add(c2);
        l[4] = l[4].wrapping_add(c3);
        FieldElement(l)
    }

    pub(crate) fn to_bytes(&self) -> [u8; 32] {
        let mut l = FieldElement::reduce_weakly(self.0).0;
        let mut q = (l[0].wrapping_add(19)) >> 51;
        q = (l[1].wrapping_add(q)) >> 51;
        q = (l[2].wrapping_add(q)) >> 51;
        q = (l[3].wrapping_add(q)) >> 51;
        q = (l[4].wrapping_add(q)) >> 51;
        l[0] = l[0].wrapping_add(19u64.wrapping_mul(q));
        l[1] = l[1].wrapping_add(l[0] >> 51);
        l[0] &= LOW_51_BITS;
        l[2] = l[2].wrapping_add(l[1] >> 51);
        l[1] &= LOW_51_BITS;
        l[3] = l[3].wrapping_add(l[2] >> 51);
        l[2] &= LOW_51_BITS;
        l[4] = l[4].wrapping_add(l[3] >> 51);
        l[3] &= LOW_51_BITS;
        l[4] &= LOW_51_BITS;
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

    fn add(&self, b: &FieldElement) -> FieldElement {
        let mut l = [0u64; 5];
        for i in 0..5 {
            l[i] = self.0[i].wrapping_add(b.0[i]);
        }
        FieldElement::reduce_weakly(l)
    }

    fn sub(&self, b: &FieldElement) -> FieldElement {
        let mut l = [0u64; 5];
        for i in 0..5 {
            l[i] = self.0[i].wrapping_add(SIXTEEN_P[i]).wrapping_sub(b.0[i]);
        }
        FieldElement::reduce_weakly(l)
    }

    fn neg(&self) -> FieldElement {
        FieldElement::ZERO.sub(self)
    }

    pub(crate) fn mul(&self, b: &FieldElement) -> FieldElement {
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
        FieldElement::carry_wide([c0, c1, c2, c3, c4])
    }

    fn carry_wide(c: [u128; 5]) -> FieldElement {
        let mut out = [0u64; 5];
        let c1 = c[1].wrapping_add(c[0] >> 51);
        out[0] = (c[0] as u64) & LOW_51_BITS;
        let c2 = c[2].wrapping_add(c1 >> 51);
        out[1] = (c1 as u64) & LOW_51_BITS;
        let c3 = c[3].wrapping_add(c2 >> 51);
        out[2] = (c2 as u64) & LOW_51_BITS;
        let c4 = c[4].wrapping_add(c3 >> 51);
        out[3] = (c3 as u64) & LOW_51_BITS;
        let carry = (c4 >> 51) as u64;
        out[4] = (c4 as u64) & LOW_51_BITS;
        out[0] = out[0].wrapping_add(carry.wrapping_mul(19));
        out[1] = out[1].wrapping_add(out[0] >> 51);
        out[0] &= LOW_51_BITS;
        FieldElement(out)
    }

    fn square(&self) -> FieldElement {
        self.mul(self)
    }

    fn square_times(&self, times: usize) -> FieldElement {
        let mut x = *self;
        for _ in 0..times {
            x = x.square();
        }
        x
    }

    fn power_2_250_minus_1_and_11(&self) -> (FieldElement, FieldElement) {
        let t0 = self.square();
        let t1 = t0.square().square();
        let t2 = self.mul(&t1);
        let t3 = t0.mul(&t2);
        let t4 = t3.square();
        let t5 = t2.mul(&t4);
        let t6 = t5.square_times(5);
        let t7 = t6.mul(&t5);
        let t8 = t7.square_times(10);
        let t9 = t8.mul(&t7);
        let t10 = t9.square_times(20);
        let t11 = t10.mul(&t9);
        let t12 = t11.square_times(10);
        let t13 = t12.mul(&t7);
        let t14 = t13.square_times(50);
        let t15 = t14.mul(&t13);
        let t16 = t15.square_times(100);
        let t17 = t16.mul(&t15);
        let t18 = t17.square_times(50);
        let t19 = t18.mul(&t13);
        (t19, t3)
    }

    fn invert(&self) -> FieldElement {
        let (t19, t3) = self.power_2_250_minus_1_and_11();
        t19.square_times(5).mul(&t3)
    }

    fn power_p_minus_5_over_8(&self) -> FieldElement {
        let (t19, _) = self.power_2_250_minus_1_and_11();
        self.mul(&t19.square_times(2))
    }

    fn power_by_public_exponent(&self, little_endian_exponent: &[u8; 32]) -> FieldElement {
        let mut result = FieldElement::ONE;
        for i in (0..256).rev() {
            result = result.square();
            if (little_endian_exponent[i / 8] >> (i % 8)) & 1 == 1 {
                result = result.mul(self);
            }
        }
        result
    }

    fn is_zero(&self) -> bool {
        self.to_bytes().iter().all(|&byte| byte == 0)
    }

    fn sign_bit(&self) -> u8 {
        self.to_bytes()[0] & 1
    }

    fn equals(&self, other: &FieldElement) -> bool {
        constant_time::equal(&self.to_bytes(), &other.to_bytes())
    }

    fn conditional_swap(a: &mut FieldElement, b: &mut FieldElement, swap: u64) {
        let mask = 0u64.wrapping_sub(swap);
        for i in 0..5 {
            let difference = mask & (a.0[i] ^ b.0[i]);
            a.0[i] ^= difference;
            b.0[i] ^= difference;
        }
    }

    fn select(mask: u64, a: &FieldElement, b: &FieldElement) -> FieldElement {
        let mut chosen = [0u64; 5];
        for i in 0..5 {
            chosen[i] = (a.0[i] & mask) | (b.0[i] & !mask);
        }
        FieldElement(chosen)
    }
}

fn clamp(scalar: &Scalar) -> Scalar {
    let mut clamped = *scalar;
    clamped[0] &= 248;
    clamped[31] &= 127;
    clamped[31] |= 64;
    clamped
}

pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let k = clamp(scalar);
    let x1 = FieldElement::from_bytes(u);
    let mut x2 = FieldElement::ONE;
    let mut z2 = FieldElement::ZERO;
    let mut x3 = x1;
    let mut z3 = FieldElement::ONE;
    let mut swap = 0u64;
    let a24 = FieldElement::from_small(A24);
    for t in (0..255).rev() {
        let bit = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= bit;
        FieldElement::conditional_swap(&mut x2, &mut x3, swap);
        FieldElement::conditional_swap(&mut z2, &mut z3, swap);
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
    FieldElement::conditional_swap(&mut x2, &mut x3, swap);
    FieldElement::conditional_swap(&mut z2, &mut z3, swap);
    x2.mul(&z2.invert()).to_bytes()
}

pub fn x25519_base(scalar: &[u8; 32]) -> [u8; 32] {
    let mut base = [0u8; 32];
    base[0] = X25519_BASE_U;
    x25519(scalar, &base)
}

#[derive(Clone, Copy)]
struct EdwardsPoint {
    x: FieldElement,
    y: FieldElement,
    z: FieldElement,
    t: FieldElement,
}

const IDENTITY: EdwardsPoint = EdwardsPoint { x: FieldElement::ZERO, y: FieldElement::ONE, z: FieldElement::ONE, t: FieldElement::ZERO };

struct Ed25519Constants {
    d: FieldElement,
    two_d: FieldElement,
    sqrt_minus_one: FieldElement,
    base: EdwardsPoint,
    group_order: Modulus,
}

fn quarter_of_p_minus_one() -> [u8; 32] {
    let mut exponent = [0xffu8; 32];
    exponent[0] = 0xfb;
    exponent[31] = 0x1f;
    exponent
}

fn encoded_base_point() -> [u8; 32] {
    let mut encoded = [0x66u8; 32];
    encoded[0] = 0x58;
    encoded
}

fn ed25519_constants() -> &'static Ed25519Constants {
    static CELL: std::sync::OnceLock<Ed25519Constants> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        let d = FieldElement::from_small(121665).neg().mul(&FieldElement::from_small(121666).invert());
        let sqrt_minus_one = FieldElement::from_small(2).power_by_public_exponent(&quarter_of_p_minus_one());
        let order = bignum::from_big_endian(&hex::decode(GROUP_ORDER_HEX).unwrap(), 4).unwrap();
        let mut constants = Ed25519Constants { d, two_d: d.add(&d), sqrt_minus_one, base: IDENTITY, group_order: Modulus::new(&order) };
        constants.base = decode_point(&constants, &encoded_base_point()).unwrap();
        constants
    })
}

fn add_points(p: &EdwardsPoint, q: &EdwardsPoint, two_d: &FieldElement) -> EdwardsPoint {
    let a = p.y.sub(&p.x).mul(&q.y.sub(&q.x));
    let b = p.y.add(&p.x).mul(&q.y.add(&q.x));
    let c = p.t.mul(two_d).mul(&q.t);
    let d = p.z.add(&p.z).mul(&q.z);
    let e = b.sub(&a);
    let f = d.sub(&c);
    let g = d.add(&c);
    let h = b.add(&a);
    EdwardsPoint { x: e.mul(&f), y: g.mul(&h), t: e.mul(&h), z: f.mul(&g) }
}

fn negate_point(p: &EdwardsPoint) -> EdwardsPoint {
    EdwardsPoint { x: p.x.neg(), y: p.y, z: p.z, t: p.t.neg() }
}

fn select_point(mask: u64, a: &EdwardsPoint, b: &EdwardsPoint) -> EdwardsPoint {
    EdwardsPoint {
        x: FieldElement::select(mask, &a.x, &b.x),
        y: FieldElement::select(mask, &a.y, &b.y),
        z: FieldElement::select(mask, &a.z, &b.z),
        t: FieldElement::select(mask, &a.t, &b.t),
    }
}

fn multiply_point(scalar: &Scalar, point: &EdwardsPoint, two_d: &FieldElement) -> EdwardsPoint {
    let mut table = [IDENTITY; 16];
    for i in 1..16 {
        table[i] = add_points(&table[i - 1], point, two_d);
    }
    let mut result = IDENTITY;
    for window in (0..64).rev() {
        for _ in 0..4 {
            result = add_points(&result, &result, two_d);
        }
        let nibble = ((scalar[window / 2] >> (4 * (window % 2))) & 15) as u64;
        let chosen = constant_time::lookup(&table, nibble, select_point);
        result = add_points(&result, &chosen, two_d);
    }
    result
}

fn encode_point(point: &EdwardsPoint) -> [u8; 32] {
    let z_inverse = point.z.invert();
    let x = point.x.mul(&z_inverse);
    let y = point.y.mul(&z_inverse);
    let mut encoded = y.to_bytes();
    encoded[31] |= x.sign_bit() << 7;
    encoded
}

fn decode_point(constants: &Ed25519Constants, encoded: &[u8; 32]) -> Option<EdwardsPoint> {
    let sign = encoded[31] >> 7;
    let mut y_bytes = *encoded;
    y_bytes[31] &= 127;
    let y = FieldElement::from_bytes(&y_bytes);
    let y_is_canonical = y.to_bytes() == y_bytes;
    if !y_is_canonical {
        return None;
    }
    let yy = y.square();
    let u = yy.sub(&FieldElement::ONE);
    let v = constants.d.mul(&yy).add(&FieldElement::ONE);
    let v3 = v.square().mul(&v);
    let v7 = v3.square().mul(&v);
    let mut x = u.mul(&v3).mul(&u.mul(&v7).power_p_minus_5_over_8());
    let vxx = v.mul(&x.square());
    if !vxx.equals(&u) {
        if !vxx.equals(&u.neg()) {
            return None;
        }
        x = x.mul(&constants.sqrt_minus_one);
    }
    if x.is_zero() && sign == 1 {
        return None;
    }
    if x.sign_bit() != sign {
        x = x.neg();
    }
    Some(EdwardsPoint { x, y, z: FieldElement::ONE, t: x.mul(&y) })
}

fn scalar_to_limbs(scalar: &Scalar) -> Vec<u64> {
    bignum::from_little_endian(scalar, 4).unwrap()
}

fn scalar_from_limbs(limbs: &[u64]) -> Scalar {
    let mut scalar = [0u8; SCALAR_SIZE];
    scalar.copy_from_slice(&bignum::to_little_endian(limbs, SCALAR_SIZE));
    scalar
}

fn reduce_modulo_group_order(constants: &Ed25519Constants, little_endian: &[u8]) -> Scalar {
    let mut big_endian = little_endian.to_vec();
    big_endian.reverse();
    scalar_from_limbs(&constants.group_order.reduce_big_endian(&big_endian))
}

fn hash_to_scalar(constants: &Ed25519Constants, parts: &[&[u8]]) -> Scalar {
    let mut hasher = Sha512::new();
    for part in parts {
        hasher.update(part);
    }
    reduce_modulo_group_order(constants, &hasher.finish())
}

#[derive(Clone)]
pub struct Ed25519Key {
    secret_scalar: Scalar,
    nonce_prefix: [u8; 32],
    pub public: [u8; 32],
}

impl Drop for Ed25519Key {
    fn drop(&mut self) {
        wipe(&mut self.secret_scalar);
        wipe(&mut self.nonce_prefix);
    }
}

impl Ed25519Key {
    pub fn from_seed(seed: &[u8; 32]) -> Ed25519Key {
        let constants = ed25519_constants();
        let expanded = Sha512::digest(seed);
        let mut scalar = [0u8; SCALAR_SIZE];
        scalar.copy_from_slice(&expanded[..32]);
        let scalar = clamp(&scalar);
        let mut nonce_prefix = [0u8; 32];
        nonce_prefix.copy_from_slice(&expanded[32..]);
        let public = encode_point(&multiply_point(&scalar, &constants.base, &constants.two_d));
        Ed25519Key { secret_scalar: reduce_modulo_group_order(constants, &scalar), nonce_prefix, public }
    }

    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_SIZE] {
        let constants = ed25519_constants();
        let order = &constants.group_order;
        let nonce = hash_to_scalar(constants, &[&self.nonce_prefix, message]);
        let commitment = encode_point(&multiply_point(&nonce, &constants.base, &constants.two_d));
        let challenge = hash_to_scalar(constants, &[&commitment, &self.public, message]);
        let mut challenge_times_secret = vec![0u64; 4];
        order.montgomery_multiply(&mut challenge_times_secret, &order.to_montgomery(&scalar_to_limbs(&challenge)), &scalar_to_limbs(&self.secret_scalar));
        let mut response = vec![0u64; 4];
        order.add(&mut response, &challenge_times_secret, &scalar_to_limbs(&nonce));
        let mut signature = [0u8; SIGNATURE_SIZE];
        signature[..32].copy_from_slice(&commitment);
        signature[32..].copy_from_slice(&scalar_from_limbs(&response));
        signature
    }
}

pub fn ed25519_verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if public.len() != 32 || signature.len() != SIGNATURE_SIZE {
        return false;
    }
    let constants = ed25519_constants();
    let mut public_bytes = [0u8; 32];
    public_bytes.copy_from_slice(public);
    let Some(public_point) = decode_point(constants, &public_bytes) else {
        return false;
    };
    let mut commitment = [0u8; 32];
    commitment.copy_from_slice(&signature[..32]);
    let mut response = [0u8; SCALAR_SIZE];
    response.copy_from_slice(&signature[32..]);
    let response_is_reduced = bignum::less_than_mask(&scalar_to_limbs(&response), &constants.group_order.value) != 0;
    if !response_is_reduced || decode_point(constants, &commitment).is_none() {
        return false;
    }
    let challenge = hash_to_scalar(constants, &[&commitment, &public_bytes, message]);
    let response_times_base = multiply_point(&response, &constants.base, &constants.two_d);
    let challenge_times_negated_public = multiply_point(&challenge, &negate_point(&public_point), &constants.two_d);
    encode_point(&add_points(&response_times_base, &challenge_times_negated_public, &constants.two_d)) == commitment
}
