use crypto::aes::AesGcm;
use crypto::chacha;
use crypto::secret::wipe;
use crypto::sha2::Hash;

pub const TLS_AES_128_GCM_SHA256: u16 = 0x1301;
pub const TLS_AES_256_GCM_SHA384: u16 = 0x1302;
pub const TLS_CHACHA20_POLY1305_SHA256: u16 = 0x1303;

pub const DEFAULT_SUITES: [u16; 3] = [TLS_CHACHA20_POLY1305_SHA256, TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384];

const NONCE_LENGTH: usize = 12;
const TLS13_LABEL_PREFIX: &[u8] = b"tls13 ";

pub fn expand_label(hash: Hash, secret: &[u8], label: &[u8], context: &[u8], length: usize) -> Vec<u8> {
    let mut info = Vec::with_capacity(4 + TLS13_LABEL_PREFIX.len() + label.len() + context.len());
    info.extend_from_slice(&(length as u16).to_be_bytes());
    info.push((TLS13_LABEL_PREFIX.len() + label.len()) as u8);
    info.extend_from_slice(TLS13_LABEL_PREFIX);
    info.extend_from_slice(label);
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hash.hkdf_expand(secret, &info, length)
}

pub fn derive_secret(hash: Hash, secret: &[u8], label: &[u8], transcript_hash: &[u8]) -> Vec<u8> {
    expand_label(hash, secret, label, transcript_hash, hash.output_size())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suite {
    pub id: u16,
    pub name: &'static str,
    pub hash: Hash,
    pub key_length: usize,
}

const SUITES: [Suite; 3] = [
    Suite { id: TLS_AES_128_GCM_SHA256, name: "TLS_AES_128_GCM_SHA256", hash: Hash::Sha256, key_length: 16 },
    Suite { id: TLS_AES_256_GCM_SHA384, name: "TLS_AES_256_GCM_SHA384", hash: Hash::Sha384, key_length: 32 },
    Suite { id: TLS_CHACHA20_POLY1305_SHA256, name: "TLS_CHACHA20_POLY1305_SHA256", hash: Hash::Sha256, key_length: 32 },
];

impl Suite {
    pub fn from_id(id: u16) -> Option<Suite> {
        SUITES.iter().copied().find(|suite| suite.id == id)
    }
}

#[derive(Clone)]
pub enum Aead {
    AesGcm(AesGcm),
    ChaCha20Poly1305([u8; 32]),
}

impl Drop for Aead {
    fn drop(&mut self) {
        if let Aead::ChaCha20Poly1305(key) = self {
            wipe(key);
        }
    }
}

impl Aead {
    pub fn new(suite: &Suite, key: &[u8]) -> Aead {
        if suite.id == TLS_CHACHA20_POLY1305_SHA256 {
            Aead::ChaCha20Poly1305(key.try_into().expect("a ChaCha20 key is 32 bytes"))
        } else {
            Aead::AesGcm(AesGcm::new(key))
        }
    }

    pub fn seal(&self, nonce: &[u8; NONCE_LENGTH], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        match self {
            Aead::AesGcm(cipher) => cipher.seal(nonce, aad, plaintext),
            Aead::ChaCha20Poly1305(key) => chacha::seal(key, nonce, aad, plaintext),
        }
    }

    pub fn open(&self, nonce: &[u8; NONCE_LENGTH], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        match self {
            Aead::AesGcm(cipher) => cipher.open(nonce, aad, sealed),
            Aead::ChaCha20Poly1305(key) => chacha::open(key, nonce, aad, sealed),
        }
    }
}

#[derive(Clone)]
pub struct TrafficKeys {
    pub suite: Suite,
    pub secret: Vec<u8>,
    pub aead: Aead,
    pub iv: [u8; NONCE_LENGTH],
    pub sequence: u64,
}

impl Drop for TrafficKeys {
    fn drop(&mut self) {
        wipe(&mut self.secret);
        wipe(&mut self.iv);
    }
}

impl TrafficKeys {
    pub fn new(suite: Suite, secret: Vec<u8>) -> TrafficKeys {
        let key = expand_label(suite.hash, &secret, b"key", b"", suite.key_length);
        let iv = expand_label(suite.hash, &secret, b"iv", b"", NONCE_LENGTH).try_into().expect("the IV is expanded to its length");
        TrafficKeys { aead: Aead::new(&suite, &key), suite, secret, iv, sequence: 0 }
    }

    pub fn next_generation(&self) -> TrafficKeys {
        let next_secret = expand_label(self.suite.hash, &self.secret, b"traffic upd", b"", self.suite.hash.output_size());
        TrafficKeys::new(self.suite, next_secret)
    }

    pub fn nonce(&self) -> [u8; NONCE_LENGTH] {
        let mut nonce = self.iv;
        let sequence = self.sequence.to_be_bytes();
        for i in 0..sequence.len() {
            nonce[NONCE_LENGTH - sequence.len() + i] ^= sequence[i];
        }
        nonce
    }

    pub fn seal(&mut self, header: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let sealed = self.aead.seal(&self.nonce(), header, plaintext);
        self.sequence += 1;
        sealed
    }

    pub fn open(&mut self, header: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let plaintext = self.aead.open(&self.nonce(), header, sealed)?;
        self.sequence += 1;
        Some(plaintext)
    }
}

pub struct KeySchedule {
    pub hash: Hash,
    pub handshake_secret: Vec<u8>,
    pub master_secret: Vec<u8>,
}

impl Drop for KeySchedule {
    fn drop(&mut self) {
        wipe(&mut self.handshake_secret);
        wipe(&mut self.master_secret);
    }
}

impl KeySchedule {
    pub fn without_psk(hash: Hash, shared_secret: &[u8]) -> KeySchedule {
        let zeros = vec![0u8; hash.output_size()];
        let early_secret = hash.hkdf_extract(&zeros, &zeros);
        let empty_hash = hash.digest(b"");
        let derived = derive_secret(hash, &early_secret, b"derived", &empty_hash);
        let handshake_secret = hash.hkdf_extract(&derived, shared_secret);
        let derived = derive_secret(hash, &handshake_secret, b"derived", &empty_hash);
        let master_secret = hash.hkdf_extract(&derived, &zeros);
        KeySchedule { hash, handshake_secret, master_secret }
    }

    pub fn handshake_traffic_secrets(&self, transcript_hash: &[u8]) -> TrafficSecrets {
        TrafficSecrets {
            client: derive_secret(self.hash, &self.handshake_secret, b"c hs traffic", transcript_hash),
            server: derive_secret(self.hash, &self.handshake_secret, b"s hs traffic", transcript_hash),
        }
    }

    pub fn application_traffic_secrets(&self, transcript_hash: &[u8]) -> TrafficSecrets {
        TrafficSecrets {
            client: derive_secret(self.hash, &self.master_secret, b"c ap traffic", transcript_hash),
            server: derive_secret(self.hash, &self.master_secret, b"s ap traffic", transcript_hash),
        }
    }

    pub fn finished_verify_data(&self, sender_handshake_secret: &[u8], transcript_hash: &[u8]) -> Vec<u8> {
        let finished_key = expand_label(self.hash, sender_handshake_secret, b"finished", b"", self.hash.output_size());
        self.hash.mac(&finished_key, transcript_hash)
    }
}

pub struct TrafficSecrets {
    pub client: Vec<u8>,
    pub server: Vec<u8>,
}

impl Drop for TrafficSecrets {
    fn drop(&mut self) {
        wipe(&mut self.client);
        wipe(&mut self.server);
    }
}
