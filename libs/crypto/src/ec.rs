use crate::bignum::{self, Modulus};
use crate::constant_time;
use crate::hmac::Hmac;
use crate::secret::wipe;
use crate::sha2::{Digest, Sha256};

pub use crate::sha2::Hash;

const UNCOMPRESSED_POINT: u8 = 4;
const DER_INTEGER: u8 = 0x02;
const DER_SEQUENCE: u8 = 0x30;
const DER_ONE_LENGTH_BYTE: u8 = 0x81;

pub struct Curve {
    pub name: &'static str,
    field: Modulus,
    order: Modulus,
    pub field_size: usize,
    b: Vec<u64>,
    generator: Point,
}

#[derive(Clone)]
pub struct Point {
    x: Vec<u64>,
    y: Vec<u64>,
    z: Vec<u64>,
}

struct CurveParameters {
    name: &'static str,
    limbs: usize,
    field_prime: &'static str,
    order: &'static str,
    b: &'static str,
    generator_x: &'static str,
    generator_y: &'static str,
}

const P256: CurveParameters = CurveParameters {
    name: "P-256",
    limbs: 4,
    field_prime: "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
    order: "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
    b: "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
    generator_x: "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
    generator_y: "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
};

const P384: CurveParameters = CurveParameters {
    name: "P-384",
    limbs: 6,
    field_prime: "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
    order: "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
    b: "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
    generator_x: "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
    generator_y: "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
};

fn limbs_from_hex(text: &str, limbs: usize) -> Vec<u64> {
    bignum::from_big_endian(&hex::decode(text).unwrap(), limbs).unwrap()
}

impl Curve {
    fn from_parameters(parameters: &CurveParameters) -> Curve {
        let limbs = parameters.limbs;
        let field = Modulus::new(&limbs_from_hex(parameters.field_prime, limbs));
        let order = Modulus::new(&limbs_from_hex(parameters.order, limbs));
        let b = field.to_montgomery(&limbs_from_hex(parameters.b, limbs));
        let generator = Point {
            x: field.to_montgomery(&limbs_from_hex(parameters.generator_x, limbs)),
            y: field.to_montgomery(&limbs_from_hex(parameters.generator_y, limbs)),
            z: field.montgomery_one.clone(),
        };
        Curve { name: parameters.name, field, order, field_size: limbs * 8, b, generator }
    }

    pub fn p256() -> &'static Curve {
        static CELL: std::sync::OnceLock<Curve> = std::sync::OnceLock::new();
        CELL.get_or_init(|| Curve::from_parameters(&P256))
    }

    pub fn p384() -> &'static Curve {
        static CELL: std::sync::OnceLock<Curve> = std::sync::OnceLock::new();
        CELL.get_or_init(|| Curve::from_parameters(&P384))
    }

    fn field_multiply(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut product = vec![0; a.len()];
        self.field.montgomery_multiply(&mut product, a, b);
        product
    }

    fn field_add(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut sum = vec![0; a.len()];
        self.field.add(&mut sum, a, b);
        sum
    }

    fn field_subtract(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut difference = vec![0; a.len()];
        self.field.subtract(&mut difference, a, b);
        difference
    }

    fn field_triple(&self, a: &[u64]) -> Vec<u64> {
        self.field_add(&self.field_add(a, a), a)
    }

    fn identity(&self) -> Point {
        let zero = vec![0; self.field.limbs()];
        Point { x: zero.clone(), y: self.field.montgomery_one.clone(), z: zero }
    }

    fn add(&self, left: &Point, right: &Point) -> Point {
        let xx = self.field_multiply(&left.x, &right.x);
        let yy = self.field_multiply(&left.y, &right.y);
        let zz = self.field_multiply(&left.z, &right.z);
        let cross_terms = |left_a: &[u64], left_b: &[u64], right_a: &[u64], right_b: &[u64], diagonal_sum: &[u64]| {
            self.field_subtract(&self.field_multiply(&self.field_add(left_a, left_b), &self.field_add(right_a, right_b)), diagonal_sum)
        };
        let xy_pairs = cross_terms(&left.x, &left.y, &right.x, &right.y, &self.field_add(&xx, &yy));
        let yz_pairs = cross_terms(&left.y, &left.z, &right.y, &right.z, &self.field_add(&yy, &zz));
        let xz_pairs = cross_terms(&left.x, &left.z, &right.x, &right.z, &self.field_add(&xx, &zz));
        let bzz3 = self.field_triple(&self.field_subtract(&xz_pairs, &self.field_multiply(&self.b, &zz)));
        let yy_minus_bzz3 = self.field_subtract(&yy, &bzz3);
        let yy_plus_bzz3 = self.field_add(&yy, &bzz3);
        let zz3 = self.field_triple(&zz);
        let bxz3 = self.field_triple(&self.field_subtract(&self.field_multiply(&self.b, &xz_pairs), &self.field_add(&zz3, &xx)));
        let xx3_minus_zz3 = self.field_subtract(&self.field_triple(&xx), &zz3);
        Point {
            x: self.field_subtract(&self.field_multiply(&yy_plus_bzz3, &xy_pairs), &self.field_multiply(&yz_pairs, &bxz3)),
            y: self.field_add(&self.field_multiply(&yy_plus_bzz3, &yy_minus_bzz3), &self.field_multiply(&xx3_minus_zz3, &bxz3)),
            z: self.field_add(&self.field_multiply(&yy_minus_bzz3, &yz_pairs), &self.field_multiply(&xy_pairs, &xx3_minus_zz3)),
        }
    }

    fn select(&self, mask: u64, a: &Point, b: &Point) -> Point {
        let limbs = self.field.limbs();
        let mut chosen = Point { x: vec![0; limbs], y: vec![0; limbs], z: vec![0; limbs] };
        bignum::select(&mut chosen.x, mask, &a.x, &b.x);
        bignum::select(&mut chosen.y, mask, &a.y, &b.y);
        bignum::select(&mut chosen.z, mask, &a.z, &b.z);
        chosen
    }

    fn multiply(&self, scalar: &[u8], point: &Point) -> Point {
        let mut table = vec![self.identity()];
        for i in 1..16 {
            let next = self.add(&table[i - 1], point);
            table.push(next);
        }
        let mut result = self.identity();
        for &byte in scalar {
            for nibble in [byte >> 4, byte & 15] {
                for _ in 0..4 {
                    result = self.add(&result, &result);
                }
                let chosen = constant_time::lookup(&table, nibble as u64, |mask, a, b| self.select(mask, a, b));
                result = self.add(&result, &chosen);
            }
        }
        result
    }

    fn to_affine(&self, point: &Point) -> Option<(Vec<u64>, Vec<u64>)> {
        if bignum::zero_mask(&point.z) != 0 {
            return None;
        }
        let z_inverse = self.field.invert_modulo_prime(&point.z);
        let x = self.field.from_montgomery(&self.field_multiply(&point.x, &z_inverse));
        let y = self.field.from_montgomery(&self.field_multiply(&point.y, &z_inverse));
        Some((x, y))
    }

    pub fn encode(&self, point: &Point) -> Option<Vec<u8>> {
        let (x, y) = self.to_affine(point)?;
        let mut encoded = vec![UNCOMPRESSED_POINT];
        encoded.extend(bignum::to_big_endian(&x, self.field_size));
        encoded.extend(bignum::to_big_endian(&y, self.field_size));
        Some(encoded)
    }

    pub fn decode(&self, bytes: &[u8]) -> Option<Point> {
        let size = self.field_size;
        if bytes.len() != 1 + 2 * size || bytes[0] != UNCOMPRESSED_POINT {
            return None;
        }
        let x = bignum::from_big_endian(&bytes[1..1 + size], self.field.limbs())?;
        let y = bignum::from_big_endian(&bytes[1 + size..], self.field.limbs())?;
        if bignum::less_than_mask(&x, &self.field.value) == 0 || bignum::less_than_mask(&y, &self.field.value) == 0 {
            return None;
        }
        let x = self.field.to_montgomery(&x);
        let y = self.field.to_montgomery(&y);
        let y_squared = self.field_multiply(&y, &y);
        let x_cubed = self.field_multiply(&self.field_multiply(&x, &x), &x);
        let x_cubed_minus_3x_plus_b = self.field_add(&self.field_subtract(&x_cubed, &self.field_triple(&x)), &self.b);
        if bignum::equal_mask(&y_squared, &x_cubed_minus_3x_plus_b) == 0 {
            return None;
        }
        Some(Point { x, y, z: self.field.montgomery_one.clone() })
    }

    fn is_valid_scalar(&self, scalar: &[u8]) -> bool {
        match bignum::from_big_endian(scalar, self.order.limbs()) {
            Some(value) => bignum::zero_mask(&value) == 0 && bignum::less_than_mask(&value, &self.order.value) != 0,
            None => false,
        }
    }

    pub fn ecdh(&self, secret: &[u8], peer: &[u8]) -> Option<Vec<u8>> {
        let peer_point = self.decode(peer)?;
        let (x, _) = self.to_affine(&self.multiply(secret, &peer_point))?;
        Some(bignum::to_big_endian(&x, self.field_size))
    }

    pub fn public_key(&self, secret: &[u8]) -> Option<Vec<u8>> {
        if !self.is_valid_scalar(secret) {
            return None;
        }
        self.encode(&self.multiply(secret, &self.generator))
    }

    fn hash_to_scalar(&self, hash: &[u8]) -> Vec<u64> {
        let order_bits = bignum::bit_length_of_public(&self.order.value);
        let mut leftmost = hash.to_vec();
        if hash.len() * 8 > order_bits {
            leftmost.truncate(order_bits.div_ceil(8));
            let excess_bits = leftmost.len() * 8 - order_bits;
            if excess_bits > 0 {
                let mut carried = 0u8;
                for byte in leftmost.iter_mut() {
                    let next_carried = *byte << (8 - excess_bits);
                    *byte = (*byte >> excess_bits) | carried;
                    carried = next_carried;
                }
            }
        }
        self.order.reduce_big_endian(&leftmost)
    }

    fn reduce_field_element_modulo_order(&self, x: &[u64]) -> Vec<u64> {
        let limbs = self.order.limbs();
        let mut reduced = vec![0; limbs];
        let borrow = bignum::subtract(&mut reduced, x, &self.order.value);
        let mut result = vec![0; limbs];
        bignum::select(&mut result, 0u64.wrapping_sub(borrow), x, &reduced);
        result
    }

    fn is_valid_signature_component(&self, value: &[u64]) -> bool {
        bignum::zero_mask(value) == 0 && bignum::less_than_mask(value, &self.order.value) != 0
    }

    pub fn ecdsa_verify(&self, public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        let Some(public_point) = self.decode(public) else {
            return false;
        };
        let limbs = self.order.limbs();
        let (Some(r), Some(s)) = (bignum::from_big_endian(r, limbs), bignum::from_big_endian(s, limbs)) else {
            return false;
        };
        if !self.is_valid_signature_component(&r) || !self.is_valid_signature_component(&s) {
            return false;
        }
        let order = &self.order;
        let e = self.hash_to_scalar(hash);
        let s_inverse = order.invert_modulo_prime(&order.to_montgomery(&s));
        let mut u1 = vec![0; limbs];
        let mut u2 = vec![0; limbs];
        order.montgomery_multiply(&mut u1, &s_inverse, &e);
        order.montgomery_multiply(&mut u2, &s_inverse, &r);
        let u1_g = self.multiply(&bignum::to_big_endian(&u1, self.field_size), &self.generator);
        let u2_q = self.multiply(&bignum::to_big_endian(&u2, self.field_size), &public_point);
        let Some((x, _)) = self.to_affine(&self.add(&u1_g, &u2_q)) else {
            return false;
        };
        self.reduce_field_element_modulo_order(&x) == r
    }

    pub fn ecdsa_sign<D: Digest>(&self, secret: &[u8], hash: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        if !self.is_valid_scalar(secret) || secret.len() != self.field_size {
            return None;
        }
        let e = self.hash_to_scalar(hash);
        let mut nonces = DeterministicNonces::<D>::new(secret, &bignum::to_big_endian(&e, self.field_size));
        loop {
            let nonce = nonces.next(self.field_size);
            if let Some(signature) = self.sign_with_nonce(secret, &e, &nonce) {
                return Some(signature);
            }
            nonces.reject();
        }
    }

    fn sign_with_nonce(&self, secret: &[u8], e: &[u64], nonce: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        if !self.is_valid_scalar(nonce) {
            return None;
        }
        let order = &self.order;
        let limbs = order.limbs();
        let (x, _) = self.to_affine(&self.multiply(nonce, &self.generator))?;
        let r = self.reduce_field_element_modulo_order(&x);
        if bignum::zero_mask(&r) != 0 {
            return None;
        }
        let k = bignum::from_big_endian(nonce, limbs)?;
        let d = bignum::from_big_endian(secret, limbs)?;
        let k_inverse = order.invert_modulo_prime(&order.to_montgomery(&k));
        let mut r_d = vec![0; limbs];
        order.montgomery_multiply(&mut r_d, &order.to_montgomery(&r), &d);
        let mut e_plus_r_d = vec![0; limbs];
        order.add(&mut e_plus_r_d, e, &r_d);
        let mut s = vec![0; limbs];
        order.montgomery_multiply(&mut s, &k_inverse, &e_plus_r_d);
        if bignum::zero_mask(&s) != 0 {
            return None;
        }
        Some((bignum::to_big_endian(&r, self.field_size), bignum::to_big_endian(&s, self.field_size)))
    }
}

struct DeterministicNonces<D: Digest> {
    key: Vec<u8>,
    value: Vec<u8>,
    digest: std::marker::PhantomData<D>,
}

impl<D: Digest> DeterministicNonces<D> {
    fn new(secret: &[u8], hashed_message: &[u8]) -> DeterministicNonces<D> {
        let mut key = vec![0u8; D::OUTPUT_SIZE];
        let mut value = vec![1u8; D::OUTPUT_SIZE];
        for separator in [0u8, 1] {
            key = Hmac::<D>::mac_parts(&key, &[&value, &[separator], secret, hashed_message]);
            value = Hmac::<D>::mac(&key, &value);
        }
        DeterministicNonces { key, value, digest: std::marker::PhantomData }
    }

    fn next(&mut self, length: usize) -> Vec<u8> {
        let mut candidate = Vec::new();
        while candidate.len() < length {
            self.value = Hmac::<D>::mac(&self.key, &self.value);
            candidate.extend_from_slice(&self.value);
        }
        candidate.truncate(length);
        candidate
    }

    fn reject(&mut self) {
        self.key = Hmac::<D>::mac_parts(&self.key, &[&self.value, &[0]]);
        self.value = Hmac::<D>::mac(&self.key, &self.value);
    }
}

fn encode_der_integer(big_endian: &[u8]) -> Vec<u8> {
    let mut start = 0;
    while start + 1 < big_endian.len() && big_endian[start] == 0 {
        start += 1;
    }
    let mut body = Vec::new();
    if big_endian[start] & 0x80 != 0 {
        body.push(0);
    }
    body.extend_from_slice(&big_endian[start..]);
    let mut encoded = vec![DER_INTEGER, body.len() as u8];
    encoded.extend(body);
    encoded
}

pub fn encode_der_signature(r: &[u8], s: &[u8]) -> Vec<u8> {
    let mut body = encode_der_integer(r);
    body.extend(encode_der_integer(s));
    let mut encoded = vec![DER_SEQUENCE];
    if body.len() >= 128 {
        encoded.push(DER_ONE_LENGTH_BYTE);
    }
    encoded.push(body.len() as u8);
    encoded.extend(body);
    encoded
}

fn read_der_length(input: &[u8], at: &mut usize) -> Option<usize> {
    let first = *input.get(*at)?;
    *at += 1;
    if first < 0x80 {
        return Some(first as usize);
    }
    if first != DER_ONE_LENGTH_BYTE {
        return None;
    }
    let length = *input.get(*at)?;
    *at += 1;
    let is_minimal = length >= 0x80;
    if !is_minimal {
        return None;
    }
    Some(length as usize)
}

fn read_der_positive_integer(input: &[u8], at: &mut usize, size: usize) -> Option<Vec<u8>> {
    if *input.get(*at)? != DER_INTEGER {
        return None;
    }
    *at += 1;
    let length = read_der_length(input, at)?;
    let end = at.checked_add(length)?;
    let body = input.get(*at..end)?;
    *at = end;
    let is_negative = body.is_empty() || body[0] & 0x80 != 0;
    let has_needless_leading_zero = body.len() > 1 && body[0] == 0 && body[1] & 0x80 == 0;
    if is_negative || has_needless_leading_zero {
        return None;
    }
    let magnitude = if body[0] == 0 { &body[1..] } else { body };
    if magnitude.len() > size {
        return None;
    }
    let mut padded = vec![0u8; size - magnitude.len()];
    padded.extend_from_slice(magnitude);
    Some(padded)
}

pub fn decode_der_signature(signature: &[u8], size: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    if *signature.first()? != DER_SEQUENCE {
        return None;
    }
    let mut at = 1;
    let length = read_der_length(signature, &mut at)?;
    if at + length != signature.len() {
        return None;
    }
    let r = read_der_positive_integer(signature, &mut at, size)?;
    let s = read_der_positive_integer(signature, &mut at, size)?;
    if at != signature.len() {
        return None;
    }
    Some((r, s))
}

pub fn ecdsa_verify_der(curve: &Curve, hash: Hash, public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some((r, s)) = decode_der_signature(signature, curve.field_size) else {
        return false;
    };
    curve.ecdsa_verify(public, &hash.digest(message), &r, &s)
}

#[derive(Clone)]
pub struct P256Key {
    secret: Vec<u8>,
    pub public: Vec<u8>,
}

impl Drop for P256Key {
    fn drop(&mut self) {
        wipe(&mut self.secret);
    }
}

impl P256Key {
    pub fn from_secret(secret: &[u8]) -> Option<P256Key> {
        if secret.len() != 32 {
            return None;
        }
        let public = Curve::p256().public_key(secret)?;
        Some(P256Key { secret: secret.to_vec(), public })
    }

    pub fn sign_sha256(&self, message: &[u8]) -> Vec<u8> {
        let (r, s) = Curve::p256().ecdsa_sign::<Sha256>(&self.secret, &Sha256::digest(message)).unwrap();
        encode_der_signature(&r, &s)
    }
}
