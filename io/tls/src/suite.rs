//! Cipher suites, and TLS 1.3's key schedule (RFC 8446, section 7).

use crypto::aes::AesGcm;
use crypto::chacha;
use crypto::hmac::{hkdf_expand, hkdf_extract, Hmac};
use crypto::sha2::{Digest, Sha256, Sha384};

pub const TLS_AES_128_GCM_SHA256: u16 = 0x1301;
pub const TLS_AES_256_GCM_SHA384: u16 = 0x1302;
pub const TLS_CHACHA20_POLY1305_SHA256: u16 = 0x1303;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HashAlg {
    Sha256,
    Sha384,
}

impl HashAlg {
    pub fn len(self) -> usize {
        match self {
            HashAlg::Sha256 => 32,
            HashAlg::Sha384 => 48,
        }
    }
    pub fn hash(self, data: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => Sha256::digest(data),
            HashAlg::Sha384 => Sha384::digest(data),
        }
    }
    pub fn hmac(self, key: &[u8], data: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => Hmac::<Sha256>::mac(key, data),
            HashAlg::Sha384 => Hmac::<Sha384>::mac(key, data),
        }
    }
    pub fn extract(self, salt: &[u8], ikm: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => hkdf_extract::<Sha256>(salt, ikm),
            HashAlg::Sha384 => hkdf_extract::<Sha384>(salt, ikm),
        }
    }
    pub fn expand(self, prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => hkdf_expand::<Sha256>(prk, info, length),
            HashAlg::Sha384 => hkdf_expand::<Sha384>(prk, info, length),
        }
    }

    /// HKDF-Expand-Label.
    pub fn expand_label(self, secret: &[u8], label: &[u8], context: &[u8], length: usize) -> Vec<u8> {
        let mut info = Vec::with_capacity(10 + label.len() + context.len());
        info.extend_from_slice(&(length as u16).to_be_bytes());
        info.push((6 + label.len()) as u8);
        info.extend_from_slice(b"tls13 ");
        info.extend_from_slice(label);
        info.push(context.len() as u8);
        info.extend_from_slice(context);
        self.expand(secret, &info, length)
    }

    /// Derive-Secret, given the transcript's hash.
    pub fn derive_secret(self, secret: &[u8], label: &[u8], transcript_hash: &[u8]) -> Vec<u8> {
        self.expand_label(secret, label, transcript_hash, self.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suite {
    pub id: u16,
    pub hash: HashAlg,
    pub key_len: usize,
}

impl Suite {
    pub fn from_id(id: u16) -> Option<Suite> {
        match id {
            TLS_AES_128_GCM_SHA256 => Some(Suite { id, hash: HashAlg::Sha256, key_len: 16 }),
            TLS_AES_256_GCM_SHA384 => Some(Suite { id, hash: HashAlg::Sha384, key_len: 32 }),
            TLS_CHACHA20_POLY1305_SHA256 => Some(Suite { id, hash: HashAlg::Sha256, key_len: 32 }),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self.id {
            TLS_AES_128_GCM_SHA256 => "TLS_AES_128_GCM_SHA256",
            TLS_AES_256_GCM_SHA384 => "TLS_AES_256_GCM_SHA384",
            _ => "TLS_CHACHA20_POLY1305_SHA256",
        }
    }
}

/// An AEAD keyed for one direction.
#[derive(Clone)]
pub enum Aead {
    Gcm(AesGcm),
    ChaCha([u8; 32]),
}

impl Aead {
    pub fn new(suite: &Suite, key: &[u8]) -> Aead {
        if suite.id == TLS_CHACHA20_POLY1305_SHA256 {
            let mut k = [0u8; 32];
            k.copy_from_slice(key);
            Aead::ChaCha(k)
        } else {
            Aead::Gcm(AesGcm::new(key))
        }
    }

    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        match self {
            Aead::Gcm(g) => g.seal(nonce, aad, plaintext),
            Aead::ChaCha(k) => chacha::seal(k, nonce, aad, plaintext),
        }
    }

    pub fn open(&self, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        match self {
            Aead::Gcm(g) => g.open(nonce, aad, sealed),
            Aead::ChaCha(k) => chacha::open(k, nonce, aad, sealed),
        }
    }
}

/// One direction's traffic protection: its secret, AEAD, IV and record sequence number.
#[derive(Clone)]
pub struct TrafficKeys {
    pub suite: Suite,
    pub secret: Vec<u8>,
    pub aead: Aead,
    pub iv: [u8; 12],
    pub sequence: u64,
}

impl TrafficKeys {
    pub fn new(suite: Suite, secret: Vec<u8>) -> TrafficKeys {
        let key = suite.hash.expand_label(&secret, b"key", b"", suite.key_len);
        let iv_bytes = suite.hash.expand_label(&secret, b"iv", b"", 12);
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&iv_bytes);
        TrafficKeys { aead: Aead::new(&suite, &key), suite, secret, iv, sequence: 0 }
    }

    /// The next generation, after a KeyUpdate.
    pub fn updated(&self) -> TrafficKeys {
        let next = self.suite.hash.expand_label(&self.secret, b"traffic upd", b"", self.suite.hash.len());
        TrafficKeys::new(self.suite, next)
    }

    /// The per-record nonce: the IV xor the sequence number.
    pub fn nonce(&self) -> [u8; 12] {
        let mut n = self.iv;
        let s = self.sequence.to_be_bytes();
        for i in 0..8 {
            n[4 + i] ^= s[i];
        }
        n
    }
}

/// The secrets of one handshake.
pub struct Schedule {
    pub hash: HashAlg,
    pub handshake_secret: Vec<u8>,
    pub master_secret: Vec<u8>,
}

impl Schedule {
    /// From the (EC)DHE shared secret; there is no PSK, so the early secret is fixed.
    pub fn new(hash: HashAlg, shared: &[u8]) -> Schedule {
        let zeros = vec![0u8; hash.len()];
        let early = hash.extract(&zeros, &zeros);
        let empty = hash.hash(b"");
        let derived = hash.derive_secret(&early, b"derived", &empty);
        let handshake_secret = hash.extract(&derived, shared);
        let derived = hash.derive_secret(&handshake_secret, b"derived", &empty);
        let master_secret = hash.extract(&derived, &zeros);
        Schedule { hash, handshake_secret, master_secret }
    }

    /// (client, server) handshake traffic secrets, over the transcript through ServerHello.
    pub fn handshake_secrets(&self, transcript_hash: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (
            self.hash.derive_secret(&self.handshake_secret, b"c hs traffic", transcript_hash),
            self.hash.derive_secret(&self.handshake_secret, b"s hs traffic", transcript_hash),
        )
    }

    /// (client, server) application traffic secrets, over the transcript through the server's
    /// Finished.
    pub fn application_secrets(&self, transcript_hash: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (
            self.hash.derive_secret(&self.master_secret, b"c ap traffic", transcript_hash),
            self.hash.derive_secret(&self.master_secret, b"s ap traffic", transcript_hash),
        )
    }

    /// A Finished message's verify_data, from the sender's handshake traffic secret.
    pub fn finished(&self, base_secret: &[u8], transcript_hash: &[u8]) -> Vec<u8> {
        let key = self.hash.expand_label(base_secret, b"finished", b"", self.hash.len());
        self.hash.hmac(&key, transcript_hash)
    }
}
