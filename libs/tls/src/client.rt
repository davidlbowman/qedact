use crate::codec::{handshake_body, handshake_message, read_whole, Reader, Writer};
use crate::error::{decode_error, illegal_parameter, unexpected_message, Alert, Error};
use crate::handshake::*;
use crate::keys::{CertifiedKey, CERTIFICATE_VERIFY_SCHEMES, OFFERED_SIGNATURE_SCHEMES};
use crate::record::TlsStream;
use crate::suite::{KeySchedule, Suite, TrafficKeys, TrafficSecrets, DEFAULT_SUITES};
use crate::verify::{self, RootStore};

const MAX_HOST_NAME_LENGTH: usize = 255;
const MAX_COOKIE_LENGTH: usize = 1 << 14;
use crate::x509::{self, Certificate};
use crypto::constant_time;
use crypto::sha2::Hash;
use std::io::{Read, Write};
use std::sync::Arc;

#[derive(Clone)]
pub struct ClientConfig {
    pub roots: Arc<RootStore>,
    pub alpn: Vec<Vec<u8>>,
    pub client_certificate: Option<CertifiedKey>,
    pub key_share_groups: Vec<u16>,
    pub suites: Vec<u16>,
    pub verification_time: Option<i64>,
}

impl ClientConfig {
    pub fn new(roots: Arc<RootStore>) -> ClientConfig {
        ClientConfig {
            roots,
            alpn: Vec::new(),
            client_certificate: None,
            key_share_groups: vec![X25519],
            suites: DEFAULT_SUITES.to_vec(),
            verification_time: None,
        }
    }
}

struct ClientHello {
    random: [u8; RANDOM_LENGTH],
    session_id: [u8; RANDOM_LENGTH],
    key_shares: Vec<(u16, EphemeralSecret, Vec<u8>)>,
    cookie: Option<Vec<u8>>,
}

impl ClientHello {
    fn new(config: &ClientConfig, host: &str) -> Result<ClientHello, Error> {
        if host.len() > MAX_HOST_NAME_LENGTH {
            return Err(Error::config("host name longer than 255 bytes"));
        }
        check_alpn_protocols(&config.alpn)?;
        let mut key_shares = Vec::new();
        for &group in &config.key_share_groups {
            let (secret, public) = EphemeralSecret::generate(group).ok_or_else(|| Error::config("unknown group"))?;
            key_shares.push((group, secret, public));
        }
        Ok(ClientHello { random: random(), session_id: random(), key_shares, cookie: None })
    }

    fn encode(&self, config: &ClientConfig, host: &str) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u16(LEGACY_VERSION).bytes(&self.random).vector(1, &self.session_id);
        writer.begin_vector(2);
        for &suite in &config.suites {
            writer.u16(suite);
        }
        writer.end_vector();
        writer.vector(1, &[0]);
        writer.begin_vector(2);
        if sends_server_name(host) {
            writer.u16(EXTENSION_SERVER_NAME).begin_vector(2).begin_vector(2).u8(HOST_NAME).vector(2, host.as_bytes()).end_vector().end_vector();
        }
        writer.u16(EXTENSION_SUPPORTED_VERSIONS).begin_vector(2).begin_vector(1).u16(TLS13).end_vector().end_vector();
        writer.u16(EXTENSION_SUPPORTED_GROUPS).begin_vector(2).begin_vector(2);
        for group in SUPPORTED_GROUPS {
            writer.u16(group);
        }
        writer.end_vector().end_vector();
        writer.u16(EXTENSION_SIGNATURE_ALGORITHMS).begin_vector(2).begin_vector(2);
        for &scheme in OFFERED_SIGNATURE_SCHEMES {
            writer.u16(scheme);
        }
        writer.end_vector().end_vector();
        writer.u16(EXTENSION_KEY_SHARE).begin_vector(2).begin_vector(2);
        for (group, _, public) in &self.key_shares {
            writer.u16(*group).vector(2, public);
        }
        writer.end_vector().end_vector();
        if !config.alpn.is_empty() {
            write_alpn_extension(&mut writer, &config.alpn);
        }
        if let Some(cookie) = &self.cookie {
            writer.u16(EXTENSION_COOKIE).begin_vector(2).vector(2, cookie).end_vector();
        }
        writer.end_vector();
        handshake_message(CLIENT_HELLO, &writer.finish())
    }
}

fn sends_server_name(host: &str) -> bool {
    !host.is_empty() && verify::parse_ip_address(host).is_none()
}

fn read_cookie(data: &[u8]) -> Result<Vec<u8>, Error> {
    let cookie = read_whole(data, |reader| reader.vector(2))?;
    if cookie.is_empty() {
        return Err(decode_error("empty cookie"));
    }
    if cookie.len() > MAX_COOKIE_LENGTH {
        return Err(illegal_parameter("cookie too long to send back"));
    }
    Ok(cookie.to_vec())
}

struct ServerHello {
    suite: Suite,
    is_hello_retry_request: bool,
    extensions: Extensions,
}

fn read_server_hello(message: &[u8], hello: &ClientHello, config: &ClientConfig) -> Result<ServerHello, Error> {
    let mut reader = Reader::new(handshake_body(message));
    let legacy_version = reader.u16()?;
    let server_random = reader.bytes(RANDOM_LENGTH)?;
    let echoed_session_id = reader.vector(1)?;
    let suite_id = reader.u16()?;
    let compression = reader.u8()?;
    let extensions = Extensions::read(&mut reader)?;
    reader.finish()?;
    let version = extensions.get(EXTENSION_SUPPORTED_VERSIONS);
    if version != Some(&TLS13.to_be_bytes()[..]) {
        let downgrade_sentinel = &server_random[RANDOM_LENGTH - 8..];
        if downgrade_sentinel == DOWNGRADE_SENTINEL_TLS12 || downgrade_sentinel == DOWNGRADE_SENTINEL_TLS11 {
            return Err(illegal_parameter("downgrade sentinel in ServerHello.random"));
        }
        if version.is_none() {
            return Err(Error::Protocol(Alert::ProtocolVersion, format!("the server chose version {legacy_version:#06x}, not TLS 1.3")));
        }
        return Err(illegal_parameter("bad supported_versions"));
    }
    if legacy_version != LEGACY_VERSION || compression != 0 {
        return Err(illegal_parameter("bad ServerHello"));
    }
    if echoed_session_id != hello.session_id {
        return Err(illegal_parameter("session id not echoed"));
    }
    let Some(suite) = Suite::from_id(suite_id).filter(|_| config.suites.contains(&suite_id)) else {
        return Err(illegal_parameter("cipher suite not offered"));
    };
    let allowed = [EXTENSION_SUPPORTED_VERSIONS, EXTENSION_KEY_SHARE, EXTENSION_COOKIE];
    if extensions.iter().any(|(extension_type, _)| !allowed.contains(&extension_type)) {
        return Err(Error::protocol(Alert::UnsupportedExtension, "extension not offered"));
    }
    if extensions.get(EXTENSION_KEY_SHARE).is_none() {
        return Err(Error::protocol(Alert::MissingExtension, "no key_share"));
    }
    Ok(ServerHello { suite, is_hello_retry_request: server_random == HELLO_RETRY_REQUEST_RANDOM, extensions })
}

impl<S: Read + Write> TlsStream<S> {
    pub fn connect(transport: S, host: &str, config: &ClientConfig) -> Result<TlsStream<S>, Error> {
        let mut stream = TlsStream::new(transport, Role::Client);
        stream.server_name = Some(host.to_string());
        match stream.client_handshake(host, config) {
            Ok(()) => Ok(stream),
            Err(error) => Err(stream.fail(error)),
        }
    }

    fn client_handshake(&mut self, host: &str, config: &ClientConfig) -> Result<(), Error> {
        let (suite, shared_secret, mut transcript) = self.negotiate_key_exchange(host, config)?;
        self.suite = Some(suite);
        let hash = suite.hash;
        let schedule = KeySchedule::without_psk(hash, &shared_secret);
        let handshake_secrets = schedule.handshake_traffic_secrets(&transcript.hash(hash));
        self.check_key_change_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, handshake_secrets.server.clone()));
        self.write_keys = Some(TrafficKeys::new(suite, handshake_secrets.client.clone()));

        self.receive_encrypted_extensions(host, config, &mut transcript)?;
        let certificate_request = self.receive_certificate_request(&mut transcript)?;
        let leaf = self.receive_server_certificate(host, config, &mut transcript)?;
        self.receive_server_certificate_verify(&leaf, hash, &mut transcript)?;
        self.receive_server_finished(&schedule, &handshake_secrets, &mut transcript)?;
        let application_secrets = schedule.application_traffic_secrets(&transcript.hash(hash));

        if let Some(request) = certificate_request {
            self.send_client_certificate(&request, config, hash, &mut transcript)?;
        }
        let verify_data = schedule.finished_verify_data(&handshake_secrets.client, &transcript.hash(hash));
        self.send_handshake(&handshake_message(FINISHED, &verify_data))?;
        self.check_key_change_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, application_secrets.server.clone()));
        self.write_keys = Some(TrafficKeys::new(suite, application_secrets.client.clone()));
        self.is_handshaking = false;
        Ok(())
    }

    fn negotiate_key_exchange(&mut self, host: &str, config: &ClientConfig) -> Result<(Suite, Vec<u8>, Transcript), Error> {
        let mut hello = ClientHello::new(config, host)?;
        let first_hello = hello.encode(config, host);
        self.send_handshake(&first_hello)?;
        let mut transcript = Transcript::starting_with(&first_hello);
        let mut suite_before_retry: Option<Suite> = None;
        loop {
            let message = self.expect_handshake_message(SERVER_HELLO, "ServerHello")?;
            let server_hello = read_server_hello(&message, &hello, config)?;
            let key_share = server_hello.extensions.get(EXTENSION_KEY_SHARE).expect("read_server_hello requires a key_share");
            if server_hello.is_hello_retry_request {
                if suite_before_retry.is_some() {
                    return Err(unexpected_message("second HelloRetryRequest"));
                }
                let group = read_whole(key_share, |reader| reader.u16())?;
                let is_new_supported_group = SUPPORTED_GROUPS.contains(&group) && hello.key_shares.iter().all(|(offered, _, _)| *offered != group);
                if !is_new_supported_group {
                    return Err(illegal_parameter("HelloRetryRequest for a group already sent, or not offered"));
                }
                suite_before_retry = Some(server_hello.suite);
                let (secret, public) = EphemeralSecret::generate(group).expect("supported groups can be generated");
                hello.key_shares = vec![(group, secret, public)];
                hello.cookie = server_hello.extensions.get(EXTENSION_COOKIE).map(read_cookie).transpose()?;
                transcript.replace_first_client_hello(server_hello.suite.hash);
                transcript.add(&message);
                self.send_compatibility_change_cipher_spec()?;
                let second_hello = hello.encode(config, host);
                self.send_handshake(&second_hello)?;
                transcript.add(&second_hello);
                continue;
            }
            if suite_before_retry.is_some_and(|suite| suite != server_hello.suite) {
                return Err(illegal_parameter("cipher suite changed after HelloRetryRequest"));
            }
            if server_hello.extensions.get(EXTENSION_COOKIE).is_some() {
                return Err(Error::protocol(Alert::UnsupportedExtension, "cookie in ServerHello"));
            }
            let (group, server_share) = read_whole(key_share, |reader| Ok((reader.u16()?, reader.vector(2)?)))?;
            let Some((_, secret, _)) = hello.key_shares.iter().find(|(offered, _, _)| *offered == group) else {
                return Err(illegal_parameter("key share for a group not offered"));
            };
            self.key_exchange_group = group;
            transcript.add(&message);
            return Ok((server_hello.suite, secret.agree(server_share)?, transcript));
        }
    }

    fn receive_encrypted_extensions(&mut self, host: &str, config: &ClientConfig, transcript: &mut Transcript) -> Result<(), Error> {
        let message = self.expect_handshake_message(ENCRYPTED_EXTENSIONS, "EncryptedExtensions")?;
        let extensions = read_whole(handshake_body(&message), Extensions::read)?;
        for (extension_type, data) in extensions.iter() {
            match extension_type {
                EXTENSION_SERVER_NAME if sends_server_name(host) => {
                    if !data.is_empty() {
                        return Err(decode_error("server_name acknowledgement with contents"));
                    }
                }
                EXTENSION_SUPPORTED_GROUPS => {
                    read_u16_list(data, 2)?;
                }
                EXTENSION_ALPN => {
                    let mut chosen = read_protocol_names(data)?;
                    if chosen.len() != 1 {
                        return Err(decode_error("ALPN must name one protocol"));
                    }
                    let chosen = chosen.remove(0);
                    if !config.alpn.contains(&chosen) {
                        return Err(illegal_parameter("ALPN protocol not offered"));
                    }
                    self.alpn = Some(chosen);
                }
                EXTENSION_KEY_SHARE | EXTENSION_SUPPORTED_VERSIONS | EXTENSION_PRE_SHARED_KEY | EXTENSION_COOKIE | EXTENSION_SIGNATURE_ALGORITHMS => {
                    return Err(illegal_parameter("extension not allowed in EncryptedExtensions"));
                }
                _ => return Err(Error::protocol(Alert::UnsupportedExtension, "extension not offered in EncryptedExtensions")),
            }
        }
        transcript.add(&message);
        Ok(())
    }

    fn receive_certificate_request(&mut self, transcript: &mut Transcript) -> Result<Option<CertificateRequest>, Error> {
        if self.peek_handshake_message_type()? != CERTIFICATE_REQUEST {
            return Ok(None);
        }
        let message = self.expect_handshake_message(CERTIFICATE_REQUEST, "CertificateRequest")?;
        let (request_context, extensions) = read_whole(handshake_body(&message), |reader| Ok((reader.vector(1)?.to_vec(), Extensions::read(reader)?)))?;
        let Some(signature_algorithms) = extensions.get(EXTENSION_SIGNATURE_ALGORITHMS) else {
            return Err(Error::protocol(Alert::MissingExtension, "CertificateRequest without signature_algorithms"));
        };
        let schemes = read_u16_list(signature_algorithms, 2)?;
        transcript.add(&message);
        Ok(Some(CertificateRequest { request_context, schemes }))
    }

    fn receive_server_certificate(&mut self, host: &str, config: &ClientConfig, transcript: &mut Transcript) -> Result<Certificate, Error> {
        let message = self.expect_handshake_message(CERTIFICATE, "Certificate")?;
        let certificate = read_certificate(handshake_body(&message))?;
        if !certificate.request_context.is_empty() {
            return Err(illegal_parameter("certificate request context from the server"));
        }
        if certificate.chain.is_empty() {
            return Err(decode_error("the server sent no certificate"));
        }
        let chain = certificate.chain.iter().map(|encoding| Certificate::parse(encoding)).collect::<Result<Vec<_>, _>>()?;
        let time = config.verification_time.unwrap_or_else(verify::unix_now);
        verify::verify_chain(&chain, &config.roots, time, x509::OID_SERVER_AUTH)?;
        verify::verify_name(&chain[0], host)?;
        self.peer_certificates = certificate.chain;
        transcript.add(&message);
        Ok(chain.into_iter().next().expect("the chain is not empty"))
    }

    fn receive_server_certificate_verify(&mut self, leaf: &Certificate, hash: Hash, transcript: &mut Transcript) -> Result<(), Error> {
        let message = self.expect_handshake_message(CERTIFICATE_VERIFY, "CertificateVerify")?;
        let certificate_verify = read_certificate_verify(handshake_body(&message))?;
        if !CERTIFICATE_VERIFY_SCHEMES.contains(&certificate_verify.scheme) {
            return Err(illegal_parameter("signature scheme not offered"));
        }
        let content = certificate_verify_content(Role::Server, &transcript.hash(hash));
        if !leaf.public_key.verifies_certificate_verify(certificate_verify.scheme, &content, &certificate_verify.signature) {
            return Err(Error::protocol(Alert::DecryptError, "the server's CertificateVerify signature is wrong"));
        }
        transcript.add(&message);
        Ok(())
    }

    fn receive_server_finished(&mut self, schedule: &KeySchedule, handshake_secrets: &TrafficSecrets, transcript: &mut Transcript) -> Result<(), Error> {
        let message = self.expect_handshake_message(FINISHED, "Finished")?;
        let expected = schedule.finished_verify_data(&handshake_secrets.server, &transcript.hash(schedule.hash));
        if !constant_time::equal(&expected, handshake_body(&message)) {
            return Err(Error::protocol(Alert::DecryptError, "the server's Finished is wrong"));
        }
        transcript.add(&message);
        Ok(())
    }

    fn send_client_certificate(&mut self, request: &CertificateRequest, config: &ClientConfig, hash: Hash, transcript: &mut Transcript) -> Result<(), Error> {
        let usable = config.client_certificate.as_ref().filter(|certified| request.schemes.contains(&certified.key.scheme()));
        let chain: &[Vec<u8>] = usable.map_or(&[], |certified| &certified.chain);
        let certificate = certificate_message(&request.request_context, chain);
        self.send_handshake(&certificate)?;
        transcript.add(&certificate);
        if let Some(certified) = usable {
            let content = certificate_verify_content(Role::Client, &transcript.hash(hash));
            let certificate_verify = certificate_verify_message(certified.key.scheme(), &certified.key.sign(&content));
            self.send_handshake(&certificate_verify)?;
            transcript.add(&certificate_verify);
        }
        Ok(())
    }
}

struct CertificateRequest {
    request_context: Vec<u8>,
    schemes: Vec<u16>,
}
