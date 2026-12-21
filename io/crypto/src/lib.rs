//! Cryptography for TLS 1.3, in Rattle's Rust dialect: SHA-2, HMAC and HKDF; AES-GCM and
//! ChaCha20-Poly1305; X25519 and P-256 ECDH; ECDSA (P-256, P-384), RSA (PKCS #1 v1.5, PSS)
//! and Ed25519 signature checks; ECDSA P-256 and Ed25519 signing; and a CSPRNG.
//!
//! Each module's documentation says what in it is constant time, and how.

pub mod aes;
pub mod bignum;
pub mod chacha;
pub mod curve25519;
pub mod ec;
pub mod hmac;
pub mod rng;
pub mod rsa;
pub mod sha2;
pub mod util;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_pk;
