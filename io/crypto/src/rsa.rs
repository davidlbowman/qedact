use crate::bignum::{self, Modulus};
use crate::sha2::Hash;

const MIN_MODULUS_BITS: usize = 1024;
const MAX_MODULUS_BITS: usize = 8192;
const MAX_EXPONENT_BYTES: usize = 8;
const PKCS1_MIN_PADDING: usize = 11;
const PSS_TRAILER: u8 = 0xbc;

#[derive(Clone, Debug)]
pub struct RsaPublicKey {
    modulus: Modulus,
    modulus_size: usize,
    pub bits: usize,
    exponent: Vec<u8>,
}

fn strip_leading_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&byte| byte != 0).unwrap_or(bytes.len());
    &bytes[start..]
}

fn is_acceptable_exponent(exponent: &[u8]) -> bool {
    let is_odd = matches!(exponent.last(), Some(&last) if last & 1 == 1);
    let is_one = exponent.len() == 1 && exponent[0] == 1;
    is_odd && !is_one && exponent.len() <= MAX_EXPONENT_BYTES
}

fn digest_info_prefix(hash: Hash) -> &'static [u8] {
    match hash {
        Hash::Sha256 => &[0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20],
        Hash::Sha384 => &[0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30],
        Hash::Sha512 => &[0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40],
    }
}

fn mgf1(hash: Hash, seed: &[u8], length: usize) -> Vec<u8> {
    let mut mask = Vec::with_capacity(length + hash.output_size());
    let mut counter: u32 = 0;
    while mask.len() < length {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        mask.extend(hash.digest(&input));
        counter += 1;
    }
    mask.truncate(length);
    mask
}

impl RsaPublicKey {
    pub fn new(modulus: &[u8], exponent: &[u8]) -> Option<RsaPublicKey> {
        let modulus = strip_leading_zeros(modulus);
        let limbs = modulus.len().div_ceil(8);
        if limbs == 0 || limbs > bignum::MAX_LIMBS {
            return None;
        }
        let modulus = bignum::from_big_endian(modulus, limbs)?;
        let bits = bignum::bit_length_of_public(&modulus);
        let is_odd = modulus[0] & 1 == 1;
        if bits < MIN_MODULUS_BITS || bits > MAX_MODULUS_BITS || !is_odd {
            return None;
        }
        let exponent = strip_leading_zeros(exponent);
        if !is_acceptable_exponent(exponent) {
            return None;
        }
        Some(RsaPublicKey { modulus: Modulus::new(&modulus), modulus_size: bits.div_ceil(8), bits, exponent: exponent.to_vec() })
    }

    fn encoded_message(&self, signature: &[u8]) -> Option<Vec<u8>> {
        if signature.len() != self.modulus_size {
            return None;
        }
        let signature = bignum::from_big_endian(signature, self.modulus.limbs())?;
        if bignum::less_than_mask(&signature, &self.modulus.value) == 0 {
            return None;
        }
        let raised = self.modulus.power_by_public_exponent(&self.modulus.to_montgomery(&signature), &self.exponent);
        Some(bignum::to_big_endian(&self.modulus.from_montgomery(&raised), self.modulus_size))
    }

    pub fn verify_pkcs1(&self, hash: Hash, message: &[u8], signature: &[u8]) -> bool {
        let Some(encoded) = self.encoded_message(signature) else {
            return false;
        };
        let prefix = digest_info_prefix(hash);
        let digest = hash.digest(message);
        let digest_info_length = prefix.len() + digest.len();
        if self.modulus_size < digest_info_length + PKCS1_MIN_PADDING {
            return false;
        }
        let mut expected = vec![0u8, 1];
        expected.extend(std::iter::repeat(0xffu8).take(self.modulus_size - digest_info_length - 3));
        expected.push(0);
        expected.extend_from_slice(prefix);
        expected.extend_from_slice(&digest);
        expected == encoded
    }

    pub fn verify_pss(&self, hash: Hash, message: &[u8], signature: &[u8], salt_length: usize) -> bool {
        let Some(full_encoded) = self.encoded_message(signature) else {
            return false;
        };
        let encoded_bits = self.bits - 1;
        let encoded_length = encoded_bits.div_ceil(8);
        let encoded = if encoded_length < self.modulus_size {
            if full_encoded[0] != 0 {
                return false;
            }
            &full_encoded[1..]
        } else {
            &full_encoded[..]
        };
        let hash_length = hash.output_size();
        let Some(shortest_encoding) = hash_length.checked_add(salt_length).and_then(|length| length.checked_add(2)) else {
            return false;
        };
        if encoded_length < shortest_encoding || encoded[encoded_length - 1] != PSS_TRAILER {
            return false;
        }
        let data_block_length = encoded_length - hash_length - 1;
        let masked_data_block = &encoded[..data_block_length];
        let encoded_hash = &encoded[data_block_length..data_block_length + hash_length];
        let unused_top_bits = 8 * encoded_length - encoded_bits;
        if unused_top_bits > 0 && masked_data_block[0] >> (8 - unused_top_bits) != 0 {
            return false;
        }
        let mask = mgf1(hash, encoded_hash, data_block_length);
        let mut data_block: Vec<u8> = masked_data_block.iter().zip(mask.iter()).map(|(byte, mask_byte)| byte ^ mask_byte).collect();
        if unused_top_bits > 0 {
            data_block[0] &= 0xff >> unused_top_bits;
        }
        let padding_length = encoded_length - hash_length - salt_length - 2;
        if data_block[..padding_length].iter().any(|&byte| byte != 0) || data_block[padding_length] != 1 {
            return false;
        }
        let salt = &data_block[padding_length + 1..];
        let mut salted_hash_input = vec![0u8; 8];
        salted_hash_input.extend_from_slice(&hash.digest(message));
        salted_hash_input.extend_from_slice(salt);
        hash.digest(&salted_hash_input) == encoded_hash
    }
}
