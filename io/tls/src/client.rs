//! The client's handshake (RFC 8446, section 4), with HelloRetryRequest and client
//! certificates.

use crate::codec::{handshake_message, Reader, Writer};
use crate::error::{decode_error, illegal, unexpected, Alert, Error};
use crate::keys::{PublicKey, SigningKey, SCHEMES};
use crate::record::TlsStream;
use crate::suite::{Schedule, Suite, TrafficKeys, TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384, TLS_CHACHA20_POLY1305_SHA256};
use crate::verify::{self, RootStore};
use crate::x509::{self, Certificate};
use crypto::curve25519::{x25519, x25519_base};
use crypto::ec::Curve;
use crypto::util::ct_eq;
use std::io::{Read, Write};
use std::sync::Arc;

pub const CLIENT_HELLO: u8 = 1;
pub const SERVER_HELLO: u8 = 2;
pub const NEW_SESSION_TICKET: u8 = 4;
pub const ENCRYPTED_EXTENSIONS: u8 = 8;
pub const CERTIFICATE: u8 = 11;
pub const CERTIFICATE_REQUEST: u8 = 13;
pub const CERTIFICATE_VERIFY: u8 = 15;
pub const FINISHED: u8 = 20;
pub const KEY_UPDATE: u8 = 24;
pub const MESSAGE_HASH: u8 = 254;

pub const EXT_SERVER_NAME: u16 = 0;
pub const EXT_SUPPORTED_GROUPS: u16 = 10;
pub const EXT_SIGNATURE_ALGORITHMS: u16 = 13;
pub const EXT_ALPN: u16 = 16;
pub const EXT_PRE_SHARED_KEY: u16 = 41;
pub const EXT_EARLY_DATA: u16 = 42;
pub const EXT_SUPPORTED_VERSIONS: u16 = 43;
pub const EXT_COOKIE: u16 = 44;
pub const EXT_PSK_MODES: u16 = 45;
pub const EXT_CERTIFICATE_AUTHORITIES: u16 = 47;
pub const EXT_SIGNATURE_ALGORITHMS_CERT: u16 = 50;
pub const EXT_KEY_SHARE: u16 = 51;

pub const X25519: u16 = 0x001d;
pub const SECP256R1: u16 = 0x0017;
pub const TLS13: u16 = 0x0304;

/// ServerHello.random for a HelloRetryRequest.
pub const HRR_RANDOM: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91, 0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb,
    0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

/// The last 8 bytes of a TLS 1.2 or 1.1 server's random when it could have done better
/// (RFC 8446, 4.1.3): seeing either means a downgrade.
pub const DOWNGRADE_TLS12: [u8; 8] = [0x44, 0x4f, 0x57, 0x4e, 0x47, 0x52, 0x44, 0x01];
pub const DOWNGRADE_TLS11: [u8; 8] = [0x44, 0x4f, 0x57, 0x4e, 0x47, 0x52, 0x44, 0x00];

/// A certificate chain (DER, leaf first) and its private key.
#[derive(Clone)]
pub struct CertifiedKey {
    pub chain: Vec<Vec<u8>>,
    pub key: SigningKey,
}

impl CertifiedKey {
    /// From PEM files: the chain, leaf first, and the private key.
    pub fn from_pem_files(chain_path: &str, key_path: &str) -> Result<CertifiedKey, Error> {
        let chain = crate::pem::certificates(&crate::pem::read_file(chain_path)?)?;
        if chain.is_empty() {
            return Err(Error::Config(format!("{chain_path}: no certificates")));
        }
        let key = SigningKey::from_pem(&crate::pem::read_file(key_path)?)?;
        let leaf = Certificate::parse(&chain[0]).map_err(|e| Error::Config(format!("{chain_path}: {e}")))?;
        let matches = match (&leaf.public_key, &key) {
            (PublicKey::P256(q), SigningKey::EcdsaP256(k)) => *q == k.public,
            (PublicKey::Ed25519(q), SigningKey::Ed25519(k)) => q.as_slice() == k.public.as_slice(),
            _ => false,
        };
        if !matches {
            return Err(Error::Config(format!("{key_path} is not the key of {chain_path}'s first certificate")));
        }
        Ok(CertifiedKey { chain, key })
    }
}

/// What a client trusts and offers.
#[derive(Clone)]
pub struct ClientConfig {
    pub roots: Arc<RootStore>,
    /// Protocols to offer by ALPN, such as `h2` or `http/1.1`, in order of preference.
    pub alpn: Vec<Vec<u8>>,
    /// A certificate to present if the server asks for one (mTLS).
    pub client_cert: Option<CertifiedKey>,
    /// Groups for the first key share, in order; the others are offered for a retry.
    pub key_share_groups: Vec<u16>,
    /// Cipher suites, in order of preference.
    pub suites: Vec<u16>,
    /// The time to check certificates at, in Unix seconds; the clock if `None`.
    pub time: Option<i64>,
}

impl ClientConfig {
    pub fn new(roots: Arc<RootStore>) -> ClientConfig {
        ClientConfig {
            roots,
            alpn: Vec::new(),
            client_cert: None,
            key_share_groups: vec![X25519],
            suites: vec![TLS_CHACHA20_POLY1305_SHA256, TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384],
            time: None,
        }
    }

    /// Trusting the CA certificates in a PEM file.
    pub fn from_ca_file(path: &str) -> Result<ClientConfig, Error> {
        Ok(ClientConfig::new(Arc::new(RootStore::from_pem_file(path)?)))
    }
}

/// A key share's private half.
pub enum Secret {
    X25519([u8; 32]),
    P256(Vec<u8>),
}

impl Secret {
    pub fn generate(group: u16) -> Option<(Secret, Vec<u8>)> {
        match group {
            X25519 => {
                let mut k = [0u8; 32];
                crypto::rng::fill(&mut k);
                let public = x25519_base(&k).to_vec();
                Some((Secret::X25519(k), public))
            }
            SECP256R1 => loop {
                let k = crypto::rng::random_bytes(32);
                if let Some(public) = Curve::p256().public_key(&k) {
                    return Some((Secret::P256(k), public));
                }
            },
            _ => None,
        }
    }

    /// The shared secret with a peer's share, or an error if that share is invalid.
    pub fn agree(&self, peer: &[u8]) -> Result<Vec<u8>, Error> {
        match self {
            Secret::X25519(k) => {
                let peer: [u8; 32] = peer.try_into().map_err(|_| illegal("bad x25519 share"))?;
                let shared = x25519(k, &peer);
                if shared.iter().all(|&b| b == 0) {
                    return Err(illegal("x25519 share of low order"));
                }
                Ok(shared.to_vec())
            }
            Secret::P256(k) => Curve::p256().ecdh(k, peer).ok_or_else(|| illegal("bad secp256r1 share")),
        }
    }
}

/// A list of extensions, refusing duplicates.
pub fn extensions(r: &mut Reader) -> Result<Vec<(u16, Vec<u8>)>, Error> {
    let mut list = r.sub(2)?;
    let mut out: Vec<(u16, Vec<u8>)> = Vec::new();
    while !list.is_empty() {
        let kind = list.u16()?;
        let data = list.vector(2)?;
        if out.iter().any(|(k, _)| *k == kind) {
            return Err(illegal("repeated extension"));
        }
        out.push((kind, data.to_vec()));
    }
    Ok(out)
}

pub fn find(exts: &[(u16, Vec<u8>)], kind: u16) -> Option<&[u8]> {
    exts.iter().find(|(k, _)| *k == kind).map(|(_, v)| v.as_slice())
}

fn write_alpn(w: &mut Writer, protocols: &[Vec<u8>]) {
    w.u16(EXT_ALPN).open(2).open(2);
    for p in protocols {
        w.vector(1, p);
    }
    w.close().close();
}

pub fn write_schemes(w: &mut Writer, kind: u16) {
    w.u16(kind).open(2).open(2);
    for s in SCHEMES {
        w.u16(*s);
    }
    w.close().close();
}

/// The content that CertificateVerify signs.
pub fn verify_content(server: bool, transcript_hash: &[u8]) -> Vec<u8> {
    let mut m = vec![0x20u8; 64];
    m.extend_from_slice(if server { b"TLS 1.3, server CertificateVerify" } else { b"TLS 1.3, client CertificateVerify" });
    m.push(0);
    m.extend_from_slice(transcript_hash);
    m
}

/// A Certificate message's chain: (DER of each, leaf first).
pub fn parse_certificate(body: &[u8]) -> Result<(Vec<u8>, Vec<Vec<u8>>), Error> {
    let mut r = Reader::new(body);
    let context = r.vector(1)?.to_vec();
    let mut list = r.sub(3)?;
    r.finish()?;
    let mut chain = Vec::new();
    while !list.is_empty() {
        let der = list.vector(3)?;
        list.vector(2)?; // per-certificate extensions, such as OCSP, are ignored
        if der.is_empty() {
            return Err(decode_error("empty certificate"));
        }
        chain.push(der.to_vec());
    }
    Ok((context, chain))
}

pub fn certificate_message(context: &[u8], chain: &[Vec<u8>]) -> Vec<u8> {
    let mut w = Writer::new();
    w.vector(1, context).open(3);
    for der in chain {
        w.vector(3, der).u16(0);
    }
    w.close();
    handshake_message(CERTIFICATE, &w.finish())
}

pub fn certificate_verify_message(scheme: u16, signature: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u16(scheme).vector(2, signature);
    handshake_message(CERTIFICATE_VERIFY, &w.finish())
}

/// A peer's CertificateVerify: its scheme and signature.
pub fn parse_certificate_verify(body: &[u8]) -> Result<(u16, Vec<u8>), Error> {
    let mut r = Reader::new(body);
    let scheme = r.u16()?;
    let sig = r.vector(2)?.to_vec();
    r.finish()?;
    Ok((scheme, sig))
}

/// The TLS 1.3 schemes allowed in CertificateVerify, which leave out PKCS #1 v1.5.
pub fn verify_scheme_allowed(scheme: u16) -> bool {
    SCHEMES.contains(&scheme) && scheme != crate::keys::RSA_PKCS1_SHA256 && scheme != crate::keys::RSA_PKCS1_SHA384 && scheme != crate::keys::RSA_PKCS1_SHA512
}

/// The message_hash that stands for the first ClientHello after a HelloRetryRequest.
pub fn message_hash(suite: &Suite, first_hello: &[u8]) -> Vec<u8> {
    handshake_message(MESSAGE_HASH, &suite.hash.hash(first_hello))
}

struct Hello {
    random: [u8; 32],
    session_id: [u8; 32],
    shares: Vec<(u16, Secret, Vec<u8>)>,
    cookie: Option<Vec<u8>>,
}

fn client_hello(config: &ClientConfig, host: &str, hello: &Hello) -> Vec<u8> {
    let mut w = Writer::new();
    w.u16(0x0303).bytes(&hello.random).vector(1, &hello.session_id);
    w.open(2);
    for s in &config.suites {
        w.u16(*s);
    }
    w.close();
    w.vector(1, &[0]);
    w.open(2);
    if verify::parse_ip(host).is_none() && !host.is_empty() {
        w.u16(EXT_SERVER_NAME).open(2).open(2).u8(0).vector(2, host.as_bytes()).close().close();
    }
    w.u16(EXT_SUPPORTED_VERSIONS).open(2).open(1).u16(TLS13).close().close();
    w.u16(EXT_SUPPORTED_GROUPS).open(2).open(2).u16(X25519).u16(SECP256R1).close().close();
    write_schemes(&mut w, EXT_SIGNATURE_ALGORITHMS);
    w.u16(EXT_KEY_SHARE).open(2).open(2);
    for (group, _, public) in &hello.shares {
        w.u16(*group).vector(2, public);
    }
    w.close().close();
    if !config.alpn.is_empty() {
        write_alpn(&mut w, &config.alpn);
    }
    if let Some(cookie) = &hello.cookie {
        w.u16(EXT_COOKIE).open(2).vector(2, cookie).close();
    }
    w.close();
    handshake_message(CLIENT_HELLO, &w.finish())
}

impl<S: Read + Write> TlsStream<S> {
    /// Makes a client's handshake over `io`, to the server `host` (a DNS name, which is also
    /// sent by SNI, or an IP address). The server's chain must lead to `config.roots` and name
    /// `host`.
    pub fn connect(io: S, host: &str, config: &ClientConfig) -> Result<TlsStream<S>, Error> {
        let mut tls = TlsStream::new(io, true);
        tls.server_name = Some(host.to_string());
        match tls.client_handshake(host, config) {
            Ok(()) => Ok(tls),
            Err(e) => Err(tls.fail(e)),
        }
    }

    fn client_handshake(&mut self, host: &str, config: &ClientConfig) -> Result<(), Error> {
        let mut random = [0u8; 32];
        crypto::rng::fill(&mut random);
        let mut session_id = [0u8; 32];
        crypto::rng::fill(&mut session_id);
        let mut shares = Vec::new();
        for g in &config.key_share_groups {
            let (secret, public) = Secret::generate(*g).ok_or_else(|| Error::Config("unknown group".to_string()))?;
            shares.push((*g, secret, public));
        }
        let mut hello = Hello { random, session_id, shares, cookie: None };
        let first = client_hello(config, host, &hello);
        self.send_handshake(&first)?;
        let mut transcript = first.clone();
        let mut retried: Option<Suite> = None;

        let (suite, shared) = loop {
            let message = self.next_handshake()?;
            if message[0] != SERVER_HELLO {
                return Err(unexpected("expected ServerHello"));
            }
            let mut r = Reader::new(&message[4..]);
            let legacy_version = r.u16()?;
            let server_random = r.bytes(32)?.to_vec();
            let echo = r.vector(1)?;
            let suite_id = r.u16()?;
            let compression = r.u8()?;
            let exts = extensions(&mut r)?;
            r.finish()?;
            let version = find(&exts, EXT_SUPPORTED_VERSIONS);
            if version != Some(&[0x03, 0x04][..]) {
                // Not TLS 1.3. A TLS 1.2 server that saw our hello must have set the sentinel.
                if server_random[24..] == DOWNGRADE_TLS12 || server_random[24..] == DOWNGRADE_TLS11 {
                    return Err(illegal("downgrade sentinel in ServerHello.random"));
                }
                if version.is_none() {
                    return Err(Error::Protocol(Alert::ProtocolVersion, format!("the server chose version {legacy_version:#06x}, not TLS 1.3")));
                }
                return Err(illegal("bad supported_versions"));
            }
            if legacy_version != 0x0303 || compression != 0 {
                return Err(illegal("bad ServerHello"));
            }
            if echo != hello.session_id {
                return Err(illegal("session id not echoed"));
            }
            let Some(suite) = Suite::from_id(suite_id).filter(|_| config.suites.contains(&suite_id)) else {
                return Err(illegal("cipher suite not offered"));
            };
            for (kind, _) in &exts {
                if *kind != EXT_SUPPORTED_VERSIONS && *kind != EXT_KEY_SHARE && *kind != EXT_COOKIE {
                    return Err(Error::Protocol(Alert::UnsupportedExtension, "extension not offered".to_string()));
                }
            }
            let share = find(&exts, EXT_KEY_SHARE).ok_or_else(|| Error::Protocol(Alert::MissingExtension, "no key_share".to_string()))?;
            if server_random == HRR_RANDOM {
                if retried.is_some() {
                    return Err(unexpected("second HelloRetryRequest"));
                }
                let mut s = Reader::new(share);
                let group = s.u16()?;
                s.finish()?;
                if hello.shares.iter().any(|(g, _, _)| *g == group) || (group != X25519 && group != SECP256R1) {
                    return Err(illegal("HelloRetryRequest for a group already sent, or not offered"));
                }
                retried = Some(suite);
                let (secret, public) = Secret::generate(group).unwrap();
                hello.shares = vec![(group, secret, public)];
                hello.cookie = find(&exts, EXT_COOKIE).map(|c| {
                    let mut cr = Reader::new(c);
                    cr.vector(2).map(|v| v.to_vec()).unwrap_or_default()
                });
                transcript = message_hash(&suite, &transcript);
                transcript.extend_from_slice(&message);
                self.write_records(crate::record::CHANGE_CIPHER_SPEC, &[1])?;
                let second = client_hello(config, host, &hello);
                self.send_handshake(&second)?;
                transcript.extend_from_slice(&second);
                continue;
            }
            if let Some(first_suite) = retried {
                if first_suite != suite {
                    return Err(illegal("cipher suite changed after HelloRetryRequest"));
                }
            }
            if find(&exts, EXT_COOKIE).is_some() {
                return Err(Error::Protocol(Alert::UnsupportedExtension, "cookie in ServerHello".to_string()));
            }
            let mut s = Reader::new(share);
            let group = s.u16()?;
            let public = s.vector(2)?;
            s.finish()?;
            let Some((_, secret, _)) = hello.shares.iter().find(|(g, _, _)| *g == group) else {
                return Err(illegal("key share for a group not offered"));
            };
            self.group = group;
            transcript.extend_from_slice(&message);
            break (suite, secret.agree(public)?);
        };
        self.suite = Some(suite);
        let hash = suite.hash;
        let schedule = Schedule::new(hash, &shared);
        let (client_hs, server_hs) = schedule.handshake_secrets(&hash.hash(&transcript));
        self.check_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, server_hs.clone()));
        // Set now, so that an alert during the rest of the handshake is protected.
        self.write_keys = Some(TrafficKeys::new(suite, client_hs.clone()));

        // EncryptedExtensions.
        let message = self.next_handshake()?;
        if message[0] != ENCRYPTED_EXTENSIONS {
            return Err(unexpected("expected EncryptedExtensions"));
        }
        let mut r = Reader::new(&message[4..]);
        let exts = extensions(&mut r)?;
        r.finish()?;
        for (kind, data) in &exts {
            match *kind {
                EXT_ALPN => {
                    let mut a = Reader::new(data);
                    let mut list = a.sub(2)?;
                    a.finish()?;
                    let chosen = list.vector(1)?.to_vec();
                    list.finish()?;
                    if !config.alpn.contains(&chosen) {
                        return Err(illegal("ALPN protocol not offered"));
                    }
                    self.alpn = Some(chosen);
                }
                EXT_SERVER_NAME | EXT_SUPPORTED_GROUPS => {}
                EXT_KEY_SHARE | EXT_SUPPORTED_VERSIONS | EXT_PRE_SHARED_KEY | EXT_COOKIE | EXT_SIGNATURE_ALGORITHMS => {
                    return Err(illegal("extension not allowed in EncryptedExtensions"));
                }
                EXT_EARLY_DATA => return Err(Error::Protocol(Alert::UnsupportedExtension, "early_data not offered".to_string())),
                _ => {}
            }
        }
        transcript.extend_from_slice(&message);

        // CertificateRequest, then Certificate and CertificateVerify.
        let mut message = self.next_handshake()?;
        let mut request: Option<(Vec<u8>, Vec<u16>)> = None;
        if message[0] == CERTIFICATE_REQUEST {
            let mut r = Reader::new(&message[4..]);
            let context = r.vector(1)?.to_vec();
            let exts = extensions(&mut r)?;
            r.finish()?;
            let algs = find(&exts, EXT_SIGNATURE_ALGORITHMS).ok_or_else(|| Error::Protocol(Alert::MissingExtension, "CertificateRequest without signature_algorithms".to_string()))?;
            let mut a = Reader::new(algs);
            let mut list = a.sub(2)?;
            let mut schemes = Vec::new();
            while !list.is_empty() {
                schemes.push(list.u16()?);
            }
            request = Some((context, schemes));
            transcript.extend_from_slice(&message);
            message = self.next_handshake()?;
        }
        if message[0] != CERTIFICATE {
            return Err(unexpected("expected Certificate"));
        }
        let (context, chain_der) = parse_certificate(&message[4..])?;
        if !context.is_empty() {
            return Err(illegal("certificate request context from the server"));
        }
        if chain_der.is_empty() {
            return Err(Error::Protocol(Alert::DecodeError, "the server sent no certificate".to_string()));
        }
        let mut chain = Vec::new();
        for der in &chain_der {
            chain.push(Certificate::parse(der)?);
        }
        let time = config.time.unwrap_or_else(verify::now);
        verify::verify_chain(&chain, &config.roots, time, x509::OID_SERVER_AUTH)?;
        verify::verify_name(&chain[0], host)?;
        self.peer_certificates = chain_der;
        transcript.extend_from_slice(&message);

        let message = self.next_handshake()?;
        if message[0] != CERTIFICATE_VERIFY {
            return Err(unexpected("expected CertificateVerify"));
        }
        let (scheme, signature) = parse_certificate_verify(&message[4..])?;
        if !verify_scheme_allowed(scheme) {
            return Err(illegal("signature scheme not offered"));
        }
        let content = verify_content(true, &hash.hash(&transcript));
        if !chain[0].public_key.verify_scheme(scheme, &content, &signature) {
            return Err(Error::Protocol(Alert::DecryptError, "the server's CertificateVerify signature is wrong".to_string()));
        }
        transcript.extend_from_slice(&message);

        let message = self.next_handshake()?;
        if message[0] != FINISHED {
            return Err(unexpected("expected Finished"));
        }
        let expected = schedule.finished(&server_hs, &hash.hash(&transcript));
        if !ct_eq(&expected, &message[4..]) {
            return Err(Error::Protocol(Alert::DecryptError, "the server's Finished is wrong".to_string()));
        }
        transcript.extend_from_slice(&message);
        let (client_ap, server_ap) = schedule.application_secrets(&hash.hash(&transcript));

        // Our second flight.
        if let Some((context, schemes)) = request {
            let usable = config.client_cert.as_ref().filter(|c| schemes.contains(&c.key.scheme()));
            match usable {
                Some(cert) => {
                    let m = certificate_message(&context, &cert.chain);
                    self.send_handshake(&m)?;
                    transcript.extend_from_slice(&m);
                    let content = verify_content(false, &hash.hash(&transcript));
                    let m = certificate_verify_message(cert.key.scheme(), &cert.key.sign(&content));
                    self.send_handshake(&m)?;
                    transcript.extend_from_slice(&m);
                }
                None => {
                    let m = certificate_message(&context, &[]);
                    self.send_handshake(&m)?;
                    transcript.extend_from_slice(&m);
                }
            }
        }
        let verify_data = schedule.finished(&client_hs, &hash.hash(&transcript));
        self.send_handshake(&handshake_message(FINISHED, &verify_data))?;
        self.check_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, server_ap));
        self.write_keys = Some(TrafficKeys::new(suite, client_ap));
        self.handshaking = false;
        Ok(())
    }
}
