//! RSA signature verification: PKCS #1 v1.5 and PSS with MGF1 (RFC 8017), for moduli of 1024
//! to 8192 bits. Only public values are involved, so none of it needs to be constant time.
//! There is no RSA signing: a server's key must be ECDSA P-256 or Ed25519.

use crate::bignum::{self, Modulus};
use crate::ec::Hash;

#[derive(Clone, Debug)]
pub struct RsaPublicKey {
    modulus: Modulus,
    /// The modulus's length in bytes.
    pub size: usize,
    pub bits: usize,
    exponent: Vec<u8>,
}

impl RsaPublicKey {
    /// From the big-endian modulus and exponent. The modulus must be odd and 1024 to 8192 bits;
    /// the exponent odd, above 1, and below 2^64.
    pub fn new(n: &[u8], e: &[u8]) -> Option<RsaPublicKey> {
        let mut i = 0;
        while i < n.len() && n[i] == 0 {
            i += 1;
        }
        let n = &n[i..];
        let limbs = n.len().div_ceil(8);
        if limbs == 0 || limbs > bignum::MAX_LIMBS {
            return None;
        }
        let m = bignum::from_be(n, limbs)?;
        let bits = bignum::bits(&m);
        if bits < 1024 || bits > 8192 || m[0] & 1 == 0 {
            return None;
        }
        let mut j = 0;
        while j < e.len() && e[j] == 0 {
            j += 1;
        }
        let e = &e[j..];
        if e.is_empty() || e.len() > 8 || e[e.len() - 1] & 1 == 0 || (e.len() == 1 && e[0] == 1) {
            return None;
        }
        Some(RsaPublicKey { modulus: Modulus::new(&m), size: bits.div_ceil(8), bits, exponent: e.to_vec() })
    }

    /// s^e mod n as `size` bytes, or `None` if the signature isn't below n or has the wrong length.
    fn apply(&self, signature: &[u8]) -> Option<Vec<u8>> {
        if signature.len() != self.size {
            return None;
        }
        let l = self.modulus.limbs();
        let s = bignum::from_be(signature, l)?;
        if bignum::lt_mask(&s, &self.modulus.m) == 0 {
            return None;
        }
        let sm = self.modulus.to_mont(&s);
        let m = self.modulus.pow(&sm, &self.exponent);
        Some(bignum::to_be(&self.modulus.from_mont(&m), self.size))
    }

    /// RSASSA-PKCS1-v1_5 verification: the encoded message is rebuilt and compared whole, so
    /// no parsing of the padding can be fooled.
    pub fn verify_pkcs1(&self, hash: Hash, message: &[u8], signature: &[u8]) -> bool {
        let Some(em) = self.apply(signature) else {
            return false;
        };
        let prefix: &[u8] = match hash {
            Hash::Sha256 => &[0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20],
            Hash::Sha384 => &[0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30],
            Hash::Sha512 => &[0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40],
        };
        let digest = hash.digest(message);
        let t_len = prefix.len() + digest.len();
        if self.size < t_len + 11 {
            return false;
        }
        let mut expected = vec![0u8, 1];
        expected.extend(std::iter::repeat(0xffu8).take(self.size - t_len - 3));
        expected.push(0);
        expected.extend_from_slice(prefix);
        expected.extend_from_slice(&digest);
        expected == em
    }

    /// RSASSA-PSS verification with MGF1 over the same hash, and a salt of `salt_len` bytes.
    pub fn verify_pss(&self, hash: Hash, message: &[u8], signature: &[u8], salt_len: usize) -> bool {
        let Some(em_full) = self.apply(signature) else {
            return false;
        };
        let em_bits = self.bits - 1;
        let em_len = em_bits.div_ceil(8);
        // If em_bits is a multiple of 8, the encoded message is one byte shorter than n, and
        // that byte must be zero.
        let em = if em_len < self.size {
            if em_full[0] != 0 {
                return false;
            }
            &em_full[1..]
        } else {
            &em_full[..]
        };
        let h_len = hash.len();
        if em_len < h_len + salt_len + 2 || em[em_len - 1] != 0xbc {
            return false;
        }
        let db_len = em_len - h_len - 1;
        let masked = &em[..db_len];
        let h = &em[db_len..db_len + h_len];
        let top_bits = 8 * em_len - em_bits;
        if top_bits > 0 && masked[0] >> (8 - top_bits) != 0 {
            return false;
        }
        let mask = mgf1(hash, h, db_len);
        let mut db: Vec<u8> = masked.iter().zip(mask.iter()).map(|(a, b)| a ^ b).collect();
        if top_bits > 0 {
            db[0] &= 0xff >> top_bits;
        }
        let ps_len = em_len - h_len - salt_len - 2;
        if db[..ps_len].iter().any(|&b| b != 0) || db[ps_len] != 1 {
            return false;
        }
        let salt = &db[ps_len + 1..];
        let m_hash = hash.digest(message);
        let mut m_prime = vec![0u8; 8];
        m_prime.extend_from_slice(&m_hash);
        m_prime.extend_from_slice(salt);
        hash.digest(&m_prime) == h
    }
}

fn mgf1(hash: Hash, seed: &[u8], length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length + 64);
    let mut counter: u32 = 0;
    while out.len() < length {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        out.extend(hash.digest(&input));
        counter += 1;
    }
    out.truncate(length);
    out
}
