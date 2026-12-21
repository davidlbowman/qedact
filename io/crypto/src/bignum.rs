use crate::constant_time::nonzero_bit;

pub const MAX_LIMBS: usize = 128;
const SMALL_LIMBS: usize = 8;

#[inline]
fn add_with_carry(a: u64, b: u64, carry: u64) -> (u64, u64) {
    let sum = (a as u128).wrapping_add(b as u128).wrapping_add(carry as u128);
    (sum as u64, (sum >> 64) as u64)
}

#[inline]
fn subtract_with_borrow(a: u64, b: u64, borrow: u64) -> (u64, u64) {
    let difference = (a as u128).wrapping_sub(b as u128).wrapping_sub(borrow as u128);
    (difference as u64, ((difference >> 64) as u64) & 1)
}

#[inline]
fn multiply_add(a: u64, b: u64, c: u64, d: u64) -> (u64, u64) {
    let product = (a as u128).wrapping_mul(b as u128).wrapping_add(c as u128).wrapping_add(d as u128);
    (product as u64, (product >> 64) as u64)
}

fn all_ones_if(bit: u64) -> u64 {
    0u64.wrapping_sub(bit)
}

pub fn add(output: &mut [u64], a: &[u64], b: &[u64]) -> u64 {
    let mut carry = 0;
    for i in 0..output.len() {
        (output[i], carry) = add_with_carry(a[i], b[i], carry);
    }
    carry
}

pub fn subtract(output: &mut [u64], a: &[u64], b: &[u64]) -> u64 {
    let mut borrow = 0;
    for i in 0..output.len() {
        (output[i], borrow) = subtract_with_borrow(a[i], b[i], borrow);
    }
    borrow
}

pub fn select(output: &mut [u64], mask: u64, a: &[u64], b: &[u64]) {
    for i in 0..output.len() {
        output[i] = (a[i] & mask) | (b[i] & !mask);
    }
}

pub fn less_than_mask(a: &[u64], b: &[u64]) -> u64 {
    let mut borrow = 0;
    for i in 0..a.len() {
        (_, borrow) = subtract_with_borrow(a[i], b[i], borrow);
    }
    all_ones_if(borrow)
}

pub fn zero_mask(a: &[u64]) -> u64 {
    let mut any = 0;
    for &limb in a {
        any |= limb;
    }
    nonzero_bit(any).wrapping_sub(1)
}

pub fn equal_mask(a: &[u64], b: &[u64]) -> u64 {
    let mut difference = 0;
    for i in 0..a.len() {
        difference |= a[i] ^ b[i];
    }
    nonzero_bit(difference).wrapping_sub(1)
}

pub fn from_big_endian(bytes: &[u8], limbs: usize) -> Option<Vec<u64>> {
    let mut value = vec![0u64; limbs];
    for (index, &byte) in bytes.iter().enumerate() {
        let position_from_least = bytes.len() - 1 - index;
        if position_from_least / 8 >= limbs {
            if byte != 0 {
                return None;
            }
            continue;
        }
        value[position_from_least / 8] |= (byte as u64) << (8 * (position_from_least % 8));
    }
    Some(value)
}

pub fn to_big_endian(value: &[u64], length: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; length];
    for index in 0..length {
        let position_from_least = length - 1 - index;
        if position_from_least / 8 < value.len() {
            bytes[index] = (value[position_from_least / 8] >> (8 * (position_from_least % 8))) as u8;
        }
    }
    bytes
}

pub fn from_little_endian(bytes: &[u8], limbs: usize) -> Option<Vec<u64>> {
    let mut reversed = bytes.to_vec();
    reversed.reverse();
    from_big_endian(&reversed, limbs)
}

pub fn to_little_endian(value: &[u64], length: usize) -> Vec<u8> {
    let mut bytes = to_big_endian(value, length);
    bytes.reverse();
    bytes
}

pub fn bit_length_of_public(value: &[u64]) -> usize {
    for i in (0..value.len()).rev() {
        if value[i] != 0 {
            return 64 * i + 64 - value[i].leading_zeros() as usize;
        }
    }
    0
}

fn negated_inverse_mod_word(odd: u64) -> u64 {
    let mut inverse: u64 = 1;
    for _ in 0..6 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));
    }
    inverse.wrapping_neg()
}

#[derive(Clone, Debug)]
pub struct Modulus {
    pub value: Vec<u64>,
    negated_inverse: u64,
    montgomery_r_squared: Vec<u64>,
    pub montgomery_one: Vec<u64>,
}

impl Modulus {
    pub fn new(value: &[u64]) -> Modulus {
        let limbs = value.len();
        assert!(limbs >= 1 && limbs <= MAX_LIMBS && value[0] & 1 == 1);
        let mut modulus = Modulus {
            value: value.to_vec(),
            negated_inverse: negated_inverse_mod_word(value[0]),
            montgomery_r_squared: vec![0; limbs],
            montgomery_one: vec![0; limbs],
        };
        let mut one = vec![0u64; limbs];
        one[0] = 1;
        modulus.montgomery_one = modulus.double_repeatedly(&one, 64 * limbs);
        modulus.montgomery_r_squared = modulus.double_repeatedly(&modulus.montgomery_one, 64 * limbs);
        modulus
    }

    fn double_repeatedly(&self, start: &[u64], times: usize) -> Vec<u64> {
        let mut value = start.to_vec();
        for _ in 0..times {
            let previous = value.clone();
            self.add(&mut value, &previous, &previous);
        }
        value
    }

    pub fn limbs(&self) -> usize {
        self.value.len()
    }

    fn with_scratch(&self, operation: impl FnOnce(&mut [u64], &mut [u64])) {
        if self.limbs() <= SMALL_LIMBS {
            let mut first = [0u64; SMALL_LIMBS + 2];
            let mut second = [0u64; SMALL_LIMBS + 2];
            operation(&mut first, &mut second);
        } else {
            let mut first = [0u64; MAX_LIMBS + 2];
            let mut second = [0u64; MAX_LIMBS + 2];
            operation(&mut first, &mut second);
        }
    }

    pub fn add(&self, output: &mut [u64], a: &[u64], b: &[u64]) {
        let limbs = self.limbs();
        self.with_scratch(|sum, reduced| {
            let carry = add(&mut sum[..limbs], a, b);
            let borrow = subtract(&mut reduced[..limbs], &sum[..limbs], &self.value);
            let sum_is_below_modulus = all_ones_if(borrow & (carry ^ 1));
            select(output, sum_is_below_modulus, &sum[..limbs], &reduced[..limbs]);
        });
    }

    pub fn subtract(&self, output: &mut [u64], a: &[u64], b: &[u64]) {
        let limbs = self.limbs();
        self.with_scratch(|difference, correction| {
            let borrow = subtract(&mut difference[..limbs], a, b);
            let went_negative = all_ones_if(borrow);
            for i in 0..limbs {
                correction[i] = self.value[i] & went_negative;
            }
            add(output, &difference[..limbs], &correction[..limbs]);
        });
    }

    pub fn montgomery_multiply(&self, output: &mut [u64], a: &[u64], b: &[u64]) {
        let limbs = self.limbs();
        self.with_scratch(|product, reduced| {
            self.montgomery_multiply_into(a, b, product);
            let borrow = subtract(&mut reduced[..limbs], &product[..limbs], &self.value);
            let product_is_below_modulus = all_ones_if(borrow & (product[limbs] ^ 1));
            select(output, product_is_below_modulus, &product[..limbs], &reduced[..limbs]);
        });
    }

    fn montgomery_multiply_into(&self, a: &[u64], b: &[u64], t: &mut [u64]) {
        let n = self.limbs();
        let m = &self.value;
        for i in 0..n {
            let mut carry = 0;
            for j in 0..n {
                (t[j], carry) = multiply_add(a[j], b[i], t[j], carry);
            }
            (t[n], t[n + 1]) = add_with_carry(t[n], carry, 0);
            let q = t[0].wrapping_mul(self.negated_inverse);
            let (_, mut carry) = multiply_add(q, m[0], t[0], 0);
            for j in 1..n {
                (t[j - 1], carry) = multiply_add(q, m[j], t[j], carry);
            }
            let (sum, top_carry) = add_with_carry(t[n], carry, 0);
            t[n - 1] = sum;
            t[n] = t[n + 1].wrapping_add(top_carry);
        }
    }

    pub fn to_montgomery(&self, a: &[u64]) -> Vec<u64> {
        let mut result = vec![0; self.limbs()];
        self.montgomery_multiply(&mut result, a, &self.montgomery_r_squared);
        result
    }

    pub fn from_montgomery(&self, a: &[u64]) -> Vec<u64> {
        let mut one = vec![0; self.limbs()];
        one[0] = 1;
        let mut result = vec![0; self.limbs()];
        self.montgomery_multiply(&mut result, a, &one);
        result
    }

    pub fn power_by_public_exponent(&self, base: &[u64], exponent: &[u8]) -> Vec<u64> {
        let mut result = self.montgomery_one.clone();
        let mut squared = vec![0u64; self.limbs()];
        for &byte in exponent {
            for bit in (0..8).rev() {
                self.montgomery_multiply(&mut squared, &result, &result);
                if (byte >> bit) & 1 == 1 {
                    self.montgomery_multiply(&mut result, &squared, base);
                } else {
                    result.copy_from_slice(&squared);
                }
            }
        }
        result
    }

    pub fn invert_modulo_prime(&self, a: &[u64]) -> Vec<u64> {
        let mut two = vec![0u64; self.limbs()];
        two[0] = 2;
        let mut exponent = vec![0u64; self.limbs()];
        subtract(&mut exponent, &self.value, &two);
        self.power_by_public_exponent(a, &to_big_endian(&exponent, self.limbs() * 8))
    }

    pub fn reduce_big_endian(&self, bytes: &[u8]) -> Vec<u64> {
        let limbs = self.limbs();
        let mut result = vec![0u64; limbs];
        let mut bit = vec![0u64; limbs];
        let mut doubled = vec![0u64; limbs];
        for &byte in bytes {
            for position in (0..8).rev() {
                self.add(&mut doubled, &result, &result);
                bit[0] = ((byte >> position) & 1) as u64;
                self.add(&mut result, &doubled, &bit);
            }
        }
        result
    }
}
