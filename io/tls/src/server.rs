//! The server's handshake, with HelloRetryRequest. It never asks for a client certificate.

use crate::client::*;
use crate::codec::{handshake_message, Reader, Writer};
use crate::error::{decode_error, illegal, unexpected, Alert, Error};
use crate::record::TlsStream;
use crate::suite::{Schedule, Suite, TrafficKeys, TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384, TLS_CHACHA20_POLY1305_SHA256};
use crypto::util::ct_eq;
use std::io::{Read, Write};

/// What a server presents.
#[derive(Clone)]
pub struct ServerConfig {
    pub cert: CertifiedKey,
    /// Protocols it speaks by ALPN, in order of preference. If the client offers ALPN and
    /// none of these, the handshake fails, as RFC 7301 asks.
    pub alpn: Vec<Vec<u8>>,
    /// Cipher suites, in order of preference.
    pub suites: Vec<u16>,
}

impl ServerConfig {
    pub fn new(cert: CertifiedKey) -> ServerConfig {
        ServerConfig { cert, alpn: Vec::new(), suites: vec![TLS_CHACHA20_POLY1305_SHA256, TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384] }
    }

    pub fn from_pem_files(chain_path: &str, key_path: &str) -> Result<ServerConfig, Error> {
        Ok(ServerConfig::new(CertifiedKey::from_pem_files(chain_path, key_path)?))
    }
}

/// What a ClientHello offers.
struct Offer {
    session_id: Vec<u8>,
    suites: Vec<u16>,
    groups: Vec<u16>,
    shares: Vec<(u16, Vec<u8>)>,
    schemes: Vec<u16>,
    alpn: Option<Vec<Vec<u8>>>,
    server_name: Option<String>,
    has_psk: bool,
}

fn u16_list(data: &[u8], width: usize) -> Result<Vec<u16>, Error> {
    let mut r = Reader::new(data);
    let mut list = r.sub(width)?;
    r.finish()?;
    let mut out = Vec::new();
    while !list.is_empty() {
        out.push(list.u16()?);
    }
    Ok(out)
}

fn parse_client_hello(body: &[u8]) -> Result<Offer, Error> {
    let mut r = Reader::new(body);
    let legacy = r.u16()?;
    r.bytes(32)?;
    let session_id = r.vector(1)?.to_vec();
    if session_id.len() > 32 {
        return Err(illegal("session id too long"));
    }
    let mut suites_r = r.sub(2)?;
    let mut suites = Vec::new();
    while !suites_r.is_empty() {
        suites.push(suites_r.u16()?);
    }
    let compression = r.vector(1)?;
    let exts = if r.is_empty() { Vec::new() } else { extensions(&mut r)? };
    r.finish()?;
    let versions = match find(&exts, EXT_SUPPORTED_VERSIONS) {
        Some(v) => {
            let mut vr = Reader::new(v);
            let mut list = vr.sub(1)?;
            vr.finish()?;
            let mut out = Vec::new();
            while !list.is_empty() {
                out.push(list.u16()?);
            }
            out
        }
        None => Vec::new(),
    };
    if !versions.contains(&TLS13) {
        return Err(Error::Protocol(Alert::ProtocolVersion, format!("the client doesn't offer TLS 1.3 (legacy version {legacy:#06x})")));
    }
    if compression != [0] {
        return Err(illegal("compression offered"));
    }
    let groups = match find(&exts, EXT_SUPPORTED_GROUPS) {
        Some(g) => u16_list(g, 2)?,
        None => Vec::new(),
    };
    let mut shares = Vec::new();
    if let Some(ks) = find(&exts, EXT_KEY_SHARE) {
        let mut kr = Reader::new(ks);
        let mut list = kr.sub(2)?;
        kr.finish()?;
        while !list.is_empty() {
            let g = list.u16()?;
            let k = list.vector(2)?.to_vec();
            if shares.iter().any(|(x, _): &(u16, Vec<u8>)| *x == g) || !groups.contains(&g) {
                return Err(illegal("bad key_share"));
            }
            shares.push((g, k));
        }
    }
    let schemes = match find(&exts, EXT_SIGNATURE_ALGORITHMS) {
        Some(s) => u16_list(s, 2)?,
        None => return Err(Error::Protocol(Alert::MissingExtension, "no signature_algorithms".to_string())),
    };
    let alpn = match find(&exts, EXT_ALPN) {
        Some(a) => {
            let mut ar = Reader::new(a);
            let mut list = ar.sub(2)?;
            ar.finish()?;
            let mut out = Vec::new();
            while !list.is_empty() {
                let p = list.vector(1)?;
                if p.is_empty() {
                    return Err(decode_error("empty ALPN protocol"));
                }
                out.push(p.to_vec());
            }
            Some(out)
        }
        None => None,
    };
    let server_name = match find(&exts, EXT_SERVER_NAME) {
        Some(s) => {
            let mut sr = Reader::new(s);
            let mut list = sr.sub(2)?;
            sr.finish()?;
            let mut name = None;
            while !list.is_empty() {
                let kind = list.u8()?;
                let n = list.vector(2)?;
                if kind == 0 {
                    name = Some(String::from_utf8_lossy(n).to_string());
                }
            }
            name
        }
        None => None,
    };
    if let Some(pos) = exts.iter().position(|(k, _)| *k == EXT_PRE_SHARED_KEY) {
        if pos != exts.len() - 1 {
            return Err(illegal("pre_shared_key not last"));
        }
    }
    Ok(Offer { session_id, suites, groups, shares, schemes, alpn, server_name, has_psk: find(&exts, EXT_PRE_SHARED_KEY).is_some() })
}

fn server_hello(random: &[u8; 32], session_id: &[u8], suite: u16, share: Option<(u16, &[u8])>, retry_group: Option<u16>) -> Vec<u8> {
    let mut w = Writer::new();
    w.u16(0x0303).bytes(random).vector(1, session_id).u16(suite).u8(0);
    w.open(2);
    w.u16(EXT_SUPPORTED_VERSIONS).open(2).u16(TLS13).close();
    if let Some((group, public)) = share {
        w.u16(EXT_KEY_SHARE).open(2).u16(group).vector(2, public).close();
    }
    if let Some(group) = retry_group {
        w.u16(EXT_KEY_SHARE).open(2).u16(group).close();
    }
    w.close();
    handshake_message(SERVER_HELLO, &w.finish())
}

impl<S: Read + Write> TlsStream<S> {
    /// Makes a server's handshake over `io`.
    pub fn accept(io: S, config: &ServerConfig) -> Result<TlsStream<S>, Error> {
        let mut tls = TlsStream::new(io, false);
        match tls.server_handshake(config) {
            Ok(()) => Ok(tls),
            Err(e) => Err(tls.fail(e)),
        }
    }

    fn server_handshake(&mut self, config: &ServerConfig) -> Result<(), Error> {
        let first = self.next_handshake()?;
        if first[0] != CLIENT_HELLO {
            return Err(unexpected("expected ClientHello"));
        }
        self.check_boundary()?;
        let offer = parse_client_hello(&first[4..])?;
        let _ = offer.has_psk; // there is no resumption, so a PSK offer is ignored
        let Some(suite) = config.suites.iter().copied().find(|s| offer.suites.contains(s)).and_then(Suite::from_id) else {
            return Err(Error::Protocol(Alert::HandshakeFailure, "no cipher suite in common".to_string()));
        };
        let scheme = config.cert.key.scheme();
        if !offer.schemes.contains(&scheme) {
            return Err(Error::Protocol(Alert::HandshakeFailure, "the client can't check our key's signatures".to_string()));
        }
        let alpn = match &offer.alpn {
            None => None,
            Some(list) => match config.alpn.iter().find(|p| list.contains(p)) {
                Some(p) => Some(p.clone()),
                None if config.alpn.is_empty() => None,
                None => return Err(Error::Protocol(Alert::NoApplicationProtocol, "no ALPN protocol in common".to_string())),
            },
        };
        self.server_name = offer.server_name.clone();
        let supported = [X25519, SECP256R1];
        let mut transcript = first.clone();
        let mut offer = offer;
        let chosen_share = offer.shares.iter().find(|(g, _)| supported.contains(g)).cloned();
        let (group, peer_share) = match chosen_share {
            Some(s) => s,
            None => {
                // A HelloRetryRequest, for a group we both support.
                let Some(group) = supported.iter().copied().find(|g| offer.groups.contains(g)) else {
                    return Err(Error::Protocol(Alert::HandshakeFailure, "no key exchange group in common".to_string()));
                };
                let hrr = server_hello(&HRR_RANDOM, &offer.session_id, suite.id, None, Some(group));
                transcript = message_hash(&suite, &transcript);
                transcript.extend_from_slice(&hrr);
                self.send_handshake(&hrr)?;
                if !offer.session_id.is_empty() {
                    self.write_records(crate::record::CHANGE_CIPHER_SPEC, &[1])?;
                }
                let second = self.next_handshake()?;
                if second[0] != CLIENT_HELLO {
                    return Err(unexpected("expected a second ClientHello"));
                }
                self.check_boundary()?;
                let again = parse_client_hello(&second[4..])?;
                if again.shares.len() != 1 || again.shares[0].0 != group || again.session_id != offer.session_id || !again.suites.contains(&suite.id) {
                    return Err(illegal("the second ClientHello doesn't follow the HelloRetryRequest"));
                }
                transcript.extend_from_slice(&second);
                offer = again;
                offer.shares[0].clone()
            }
        };
        let (secret, public) = Secret::generate(group).unwrap();
        let shared = secret.agree(&peer_share)?;
        self.group = group;
        self.suite = Some(suite);
        let mut random = [0u8; 32];
        crypto::rng::fill(&mut random);
        let hello = server_hello(&random, &offer.session_id, suite.id, Some((group, &public)), None);
        self.send_handshake(&hello)?;
        transcript.extend_from_slice(&hello);
        // The compatibility change_cipher_spec goes before the first protected record, unless
        // it followed a HelloRetryRequest.
        self.ccs_pending = !offer.session_id.is_empty() && transcript[0] == CLIENT_HELLO;
        let hash = suite.hash;
        let schedule = Schedule::new(hash, &shared);
        let (client_hs, server_hs) = schedule.handshake_secrets(&hash.hash(&transcript));
        self.write_keys = Some(TrafficKeys::new(suite, server_hs.clone()));

        let mut w = Writer::new();
        w.open(2);
        if let Some(p) = &alpn {
            w.u16(EXT_ALPN).open(2).open(2).vector(1, p).close().close();
        }
        w.close();
        let mut flight = handshake_message(ENCRYPTED_EXTENSIONS, &w.finish());
        transcript.extend_from_slice(&flight);
        let cert = certificate_message(&[], &config.cert.chain);
        transcript.extend_from_slice(&cert);
        flight.extend_from_slice(&cert);
        let content = verify_content(true, &hash.hash(&transcript));
        let cv = certificate_verify_message(scheme, &config.cert.key.sign(&content));
        transcript.extend_from_slice(&cv);
        flight.extend_from_slice(&cv);
        let fin = handshake_message(FINISHED, &schedule.finished(&server_hs, &hash.hash(&transcript)));
        transcript.extend_from_slice(&fin);
        flight.extend_from_slice(&fin);
        self.send_handshake(&flight)?;
        self.alpn = alpn;
        let (client_ap, server_ap) = schedule.application_secrets(&hash.hash(&transcript));

        self.read_keys = Some(TrafficKeys::new(suite, client_hs.clone()));
        let message = self.next_handshake()?;
        if message[0] != FINISHED {
            return Err(unexpected("expected the client's Finished"));
        }
        let expected = schedule.finished(&client_hs, &hash.hash(&transcript));
        if !ct_eq(&expected, &message[4..]) {
            return Err(Error::Protocol(Alert::DecryptError, "the client's Finished is wrong".to_string()));
        }
        self.check_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, client_ap));
        self.write_keys = Some(TrafficKeys::new(suite, server_ap));
        self.handshaking = false;
        Ok(())
    }
}
