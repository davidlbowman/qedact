use crate::codec::{handshake_message, read_whole, Reader, Writer};
use crate::error::{decode_error, illegal_parameter, Error};
use crypto::sha2::Hash;
use crypto::curve25519::{x25519, x25519_base};
use crypto::ec::Curve;
use crypto::secret::wipe;

pub const CLIENT_HELLO: u8 = 1;
pub const SERVER_HELLO: u8 = 2;
pub const NEW_SESSION_TICKET: u8 = 4;
pub const ENCRYPTED_EXTENSIONS: u8 = 8;
pub const CERTIFICATE: u8 = 11;
pub const CERTIFICATE_REQUEST: u8 = 13;
pub const CERTIFICATE_VERIFY: u8 = 15;
pub const FINISHED: u8 = 20;
pub const KEY_UPDATE: u8 = 24;
const MESSAGE_HASH: u8 = 254;

pub const EXTENSION_SERVER_NAME: u16 = 0;
pub const EXTENSION_SUPPORTED_GROUPS: u16 = 10;
pub const EXTENSION_SIGNATURE_ALGORITHMS: u16 = 13;
pub const EXTENSION_ALPN: u16 = 16;
pub const EXTENSION_PRE_SHARED_KEY: u16 = 41;
pub const EXTENSION_EARLY_DATA: u16 = 42;
pub const EXTENSION_SUPPORTED_VERSIONS: u16 = 43;
pub const EXTENSION_COOKIE: u16 = 44;
pub const EXTENSION_KEY_SHARE: u16 = 51;

pub const X25519: u16 = 0x001d;
pub const SECP256R1: u16 = 0x0017;
pub const SUPPORTED_GROUPS: [u16; 2] = [X25519, SECP256R1];

pub const TLS13: u16 = 0x0304;
pub const LEGACY_VERSION: u16 = 0x0303;
pub const HOST_NAME: u8 = 0;
pub const RANDOM_LENGTH: usize = 32;

pub const HELLO_RETRY_REQUEST_RANDOM: [u8; RANDOM_LENGTH] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91, 0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb,
    0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

pub const DOWNGRADE_SENTINEL_TLS12: [u8; 8] = [0x44, 0x4f, 0x57, 0x4e, 0x47, 0x52, 0x44, 0x01];
pub const DOWNGRADE_SENTINEL_TLS11: [u8; 8] = [0x44, 0x4f, 0x57, 0x4e, 0x47, 0x52, 0x44, 0x00];

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Client,
    Server,
}

pub fn random() -> [u8; RANDOM_LENGTH] {
    let mut random = [0u8; RANDOM_LENGTH];
    crypto::rng::fill(&mut random);
    random
}

pub struct Transcript {
    messages: Vec<u8>,
}

impl Transcript {
    pub fn starting_with(message: &[u8]) -> Transcript {
        Transcript { messages: message.to_vec() }
    }

    pub fn add(&mut self, message: &[u8]) {
        self.messages.extend_from_slice(message);
    }

    pub fn hash(&self, hash: Hash) -> Vec<u8> {
        hash.digest(&self.messages)
    }

    pub fn replace_first_client_hello(&mut self, hash: Hash) {
        self.messages = handshake_message(MESSAGE_HASH, &self.hash(hash));
    }
}

pub enum EphemeralSecret {
    X25519([u8; 32]),
    P256(Vec<u8>),
}

impl Drop for EphemeralSecret {
    fn drop(&mut self) {
        match self {
            EphemeralSecret::X25519(secret) => wipe(secret),
            EphemeralSecret::P256(secret) => wipe(secret),
        }
    }
}

impl EphemeralSecret {
    pub fn generate(group: u16) -> Option<(EphemeralSecret, Vec<u8>)> {
        match group {
            X25519 => {
                let mut secret = [0u8; 32];
                crypto::rng::fill(&mut secret);
                let public = x25519_base(&secret).to_vec();
                Some((EphemeralSecret::X25519(secret), public))
            }
            SECP256R1 => loop {
                let secret = crypto::rng::random_bytes(32);
                if let Some(public) = Curve::p256().public_key(&secret) {
                    return Some((EphemeralSecret::P256(secret), public));
                }
            },
            _ => None,
        }
    }

    pub fn agree(&self, peer_share: &[u8]) -> Result<Vec<u8>, Error> {
        match self {
            EphemeralSecret::X25519(secret) => {
                let peer_share: [u8; 32] = peer_share.try_into().map_err(|_| illegal_parameter("bad x25519 share"))?;
                let shared = x25519(secret, &peer_share);
                if shared.iter().all(|&byte| byte == 0) {
                    return Err(illegal_parameter("x25519 share of low order"));
                }
                Ok(shared.to_vec())
            }
            EphemeralSecret::P256(secret) => Curve::p256().ecdh(secret, peer_share).ok_or_else(|| illegal_parameter("bad secp256r1 share")),
        }
    }
}

pub struct Extensions(Vec<(u16, Vec<u8>)>);

impl Extensions {
    pub fn read(reader: &mut Reader) -> Result<Extensions, Error> {
        let mut list = reader.vector_reader(2)?;
        let mut extensions: Vec<(u16, Vec<u8>)> = Vec::new();
        while !list.is_empty() {
            let extension_type = list.u16()?;
            let data = list.vector(2)?;
            if extensions.iter().any(|(seen, _)| *seen == extension_type) {
                return Err(illegal_parameter("repeated extension"));
            }
            extensions.push((extension_type, data.to_vec()));
        }
        Ok(Extensions(extensions))
    }

    pub fn none() -> Extensions {
        Extensions(Vec::new())
    }

    pub fn get(&self, extension_type: u16) -> Option<&[u8]> {
        self.0.iter().find(|(seen, _)| *seen == extension_type).map(|(_, data)| data.as_slice())
    }

    pub fn iter(&self) -> impl Iterator<Item = (u16, &[u8])> + '_ {
        self.0.iter().map(|(extension_type, data)| (*extension_type, data.as_slice()))
    }

    pub fn is_last(&self, extension_type: u16) -> bool {
        self.0.last().map(|(last, _)| *last) == Some(extension_type)
    }
}

pub fn read_u16_list(data: &[u8], width: usize) -> Result<Vec<u16>, Error> {
    read_whole(data, |reader| reader.u16_vector(width))
}

pub fn read_protocol_names(data: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    read_whole(data, |reader| {
        let mut list = reader.vector_reader(2)?;
        let mut names = Vec::new();
        while !list.is_empty() {
            let name = list.vector(1)?;
            if name.is_empty() {
                return Err(decode_error("empty ALPN protocol"));
            }
            names.push(name.to_vec());
        }
        Ok(names)
    })
}

const MAX_ALPN_LIST_LENGTH: usize = 1 << 12;

pub fn check_alpn_protocols(protocols: &[Vec<u8>]) -> Result<(), Error> {
    let each_fits = protocols.iter().all(|protocol| !protocol.is_empty() && protocol.len() <= u8::MAX as usize);
    let list_length: usize = protocols.iter().map(|protocol| protocol.len() + 1).sum();
    if !each_fits || list_length > MAX_ALPN_LIST_LENGTH {
        return Err(Error::config("ALPN protocols must be 1 to 255 bytes, and 4 KiB in all"));
    }
    Ok(())
}

pub fn write_alpn_extension(writer: &mut Writer, protocols: &[Vec<u8>]) {
    writer.u16(EXTENSION_ALPN).begin_vector(2).begin_vector(2);
    for protocol in protocols {
        writer.vector(1, protocol);
    }
    writer.end_vector().end_vector();
}

pub fn certificate_verify_content(signer: Role, transcript_hash: &[u8]) -> Vec<u8> {
    let mut content = vec![0x20u8; 64];
    content.extend_from_slice(match signer {
        Role::Server => b"TLS 1.3, server CertificateVerify",
        Role::Client => b"TLS 1.3, client CertificateVerify",
    });
    content.push(0);
    content.extend_from_slice(transcript_hash);
    content
}

pub struct CertificateMessage {
    pub request_context: Vec<u8>,
    pub chain: Vec<Vec<u8>>,
}

pub fn read_certificate(body: &[u8]) -> Result<CertificateMessage, Error> {
    read_whole(body, |reader| {
        let request_context = reader.vector(1)?.to_vec();
        let mut entries = reader.vector_reader(3)?;
        let mut chain = Vec::new();
        while !entries.is_empty() {
            let encoding = entries.vector(3)?;
            let _ignored_extensions = entries.vector(2)?;
            if encoding.is_empty() {
                return Err(decode_error("empty certificate"));
            }
            chain.push(encoding.to_vec());
        }
        Ok(CertificateMessage { request_context, chain })
    })
}

pub fn certificate_message(request_context: &[u8], chain: &[Vec<u8>]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.vector(1, request_context).begin_vector(3);
    for encoding in chain {
        writer.vector(3, encoding).u16(0);
    }
    writer.end_vector();
    handshake_message(CERTIFICATE, &writer.finish())
}

pub struct CertificateVerify {
    pub scheme: u16,
    pub signature: Vec<u8>,
}

pub fn read_certificate_verify(body: &[u8]) -> Result<CertificateVerify, Error> {
    read_whole(body, |reader| Ok(CertificateVerify { scheme: reader.u16()?, signature: reader.vector(2)?.to_vec() }))
}

pub fn certificate_verify_message(scheme: u16, signature: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u16(scheme).vector(2, signature);
    handshake_message(CERTIFICATE_VERIFY, &writer.finish())
}

pub fn key_update_message(request_peer_update: bool) -> Vec<u8> {
    handshake_message(KEY_UPDATE, &[request_peer_update as u8])
}
