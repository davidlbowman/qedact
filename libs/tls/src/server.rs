use crate::codec::{handshake_body, handshake_message, read_whole, Reader, Writer};
use crate::error::{illegal_parameter, Alert, Error};
use crate::handshake::*;
use crate::keys::CertifiedKey;
use crate::record::TlsStream;
use crate::suite::{KeySchedule, Suite, TrafficKeys, DEFAULT_SUITES};
use crypto::constant_time;
use std::io::{Read, Write};

const MAX_SESSION_ID_LENGTH: usize = 32;

#[derive(Clone)]
pub struct ServerConfig {
    pub certificate: CertifiedKey,
    pub alpn: Vec<Vec<u8>>,
    pub suites: Vec<u16>,
}

impl ServerConfig {
    pub fn new(certificate: CertifiedKey) -> ServerConfig {
        ServerConfig { certificate, alpn: Vec::new(), suites: DEFAULT_SUITES.to_vec() }
    }

    pub fn from_pem_files(chain_path: &str, key_path: &str) -> Result<ServerConfig, Error> {
        Ok(ServerConfig::new(CertifiedKey::from_pem_files(chain_path, key_path)?))
    }

    fn choose_alpn(&self, offered: Option<&Vec<Vec<u8>>>) -> Result<Option<Vec<u8>>, Error> {
        let Some(offered) = offered else {
            return Ok(None);
        };
        match self.alpn.iter().find(|protocol| offered.contains(protocol)) {
            Some(protocol) => Ok(Some(protocol.clone())),
            None if self.alpn.is_empty() => Ok(None),
            None => Err(Error::protocol(Alert::NoApplicationProtocol, "no ALPN protocol in common")),
        }
    }
}

struct ClientOffer {
    session_id: Vec<u8>,
    suites: Vec<u16>,
    groups: Vec<u16>,
    key_shares: Vec<(u16, Vec<u8>)>,
    signature_schemes: Vec<u16>,
    alpn: Option<Vec<Vec<u8>>>,
    server_name: Option<String>,
}

fn read_key_shares(data: &[u8], groups: &[u16]) -> Result<Vec<(u16, Vec<u8>)>, Error> {
    read_whole(data, |reader| {
        let mut list = reader.vector_reader(2)?;
        let mut key_shares: Vec<(u16, Vec<u8>)> = Vec::new();
        while !list.is_empty() {
            let group = list.u16()?;
            let share = list.vector(2)?.to_vec();
            if key_shares.iter().any(|(seen, _)| *seen == group) || !groups.contains(&group) {
                return Err(illegal_parameter("bad key_share"));
            }
            key_shares.push((group, share));
        }
        Ok(key_shares)
    })
}

fn read_server_name(data: &[u8]) -> Result<Option<String>, Error> {
    read_whole(data, |reader| {
        let mut list = reader.vector_reader(2)?;
        let mut host_name = None;
        while !list.is_empty() {
            let name_type = list.u8()?;
            let name = list.vector(2)?;
            if name_type == HOST_NAME {
                host_name = Some(String::from_utf8_lossy(name).to_string());
            }
        }
        Ok(host_name)
    })
}

fn read_client_hello(body: &[u8]) -> Result<ClientOffer, Error> {
    let mut reader = Reader::new(body);
    let legacy_version = reader.u16()?;
    let _random = reader.bytes(RANDOM_LENGTH)?;
    let session_id = reader.vector(1)?.to_vec();
    if session_id.len() > MAX_SESSION_ID_LENGTH {
        return Err(illegal_parameter("session id too long"));
    }
    let suites = reader.u16_vector(2)?;
    let compression_methods = reader.vector(1)?;
    let extensions = if reader.is_empty() { Extensions::none() } else { Extensions::read(&mut reader)? };
    reader.finish()?;
    let versions = match extensions.get(EXTENSION_SUPPORTED_VERSIONS) {
        Some(data) => read_u16_list(data, 1)?,
        None => Vec::new(),
    };
    if !versions.contains(&TLS13) {
        return Err(Error::Protocol(Alert::ProtocolVersion, format!("the client doesn't offer TLS 1.3 (legacy version {legacy_version:#06x})")));
    }
    if compression_methods != [0] {
        return Err(illegal_parameter("compression offered"));
    }
    let groups = match extensions.get(EXTENSION_SUPPORTED_GROUPS) {
        Some(data) => read_u16_list(data, 2)?,
        None => Vec::new(),
    };
    let key_shares = match extensions.get(EXTENSION_KEY_SHARE) {
        Some(data) => read_key_shares(data, &groups)?,
        None => Vec::new(),
    };
    let Some(signature_algorithms) = extensions.get(EXTENSION_SIGNATURE_ALGORITHMS) else {
        return Err(Error::protocol(Alert::MissingExtension, "no signature_algorithms"));
    };
    let signature_schemes = read_u16_list(signature_algorithms, 2)?;
    let alpn = extensions.get(EXTENSION_ALPN).map(read_protocol_names).transpose()?;
    let server_name = match extensions.get(EXTENSION_SERVER_NAME) {
        Some(data) => read_server_name(data)?,
        None => None,
    };
    if extensions.get(EXTENSION_PRE_SHARED_KEY).is_some() && !extensions.is_last(EXTENSION_PRE_SHARED_KEY) {
        return Err(illegal_parameter("pre_shared_key not last"));
    }
    Ok(ClientOffer { session_id, suites, groups, key_shares, signature_schemes, alpn, server_name })
}

pub(crate) enum ServerHelloKeyShare<'a> {
    Chosen(u16, &'a [u8]),
    RetryWith(u16),
}

pub(crate) fn server_hello(random: &[u8; RANDOM_LENGTH], session_id: &[u8], suite: u16, key_share: ServerHelloKeyShare) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u16(LEGACY_VERSION).bytes(random).vector(1, session_id).u16(suite).u8(0);
    writer.begin_vector(2);
    writer.u16(EXTENSION_SUPPORTED_VERSIONS).begin_vector(2).u16(TLS13).end_vector();
    writer.u16(EXTENSION_KEY_SHARE).begin_vector(2);
    match key_share {
        ServerHelloKeyShare::Chosen(group, public) => writer.u16(group).vector(2, public),
        ServerHelloKeyShare::RetryWith(group) => writer.u16(group),
    };
    writer.end_vector();
    writer.end_vector();
    handshake_message(SERVER_HELLO, &writer.finish())
}

pub(crate) fn encrypted_extensions(alpn: Option<&[u8]>) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.begin_vector(2);
    if let Some(protocol) = alpn {
        write_alpn_extension(&mut writer, &[protocol.to_vec()]);
    }
    writer.end_vector();
    handshake_message(ENCRYPTED_EXTENSIONS, &writer.finish())
}

impl<S: Read + Write> TlsStream<S> {
    pub fn accept(transport: S, config: &ServerConfig) -> Result<TlsStream<S>, Error> {
        let mut stream = TlsStream::new(transport, Role::Server);
        match stream.server_handshake(config) {
            Ok(()) => Ok(stream),
            Err(error) => Err(stream.fail(error)),
        }
    }

    fn receive_client_hello(&mut self, expected: &str) -> Result<(Vec<u8>, ClientOffer), Error> {
        let message = self.expect_handshake_message(CLIENT_HELLO, expected)?;
        self.may_receive_change_cipher_spec = true;
        self.check_key_change_boundary()?;
        let offer = read_client_hello(handshake_body(&message))?;
        Ok((message, offer))
    }

    fn server_handshake(&mut self, config: &ServerConfig) -> Result<(), Error> {
        check_alpn_protocols(&config.alpn)?;
        let (first_hello, offer) = self.receive_client_hello("ClientHello")?;
        let Some(suite) = config.suites.iter().copied().find(|suite| offer.suites.contains(suite)).and_then(Suite::from_id) else {
            return Err(Error::protocol(Alert::HandshakeFailure, "no cipher suite in common"));
        };
        let scheme = config.certificate.key.scheme();
        if !offer.signature_schemes.contains(&scheme) {
            return Err(Error::protocol(Alert::HandshakeFailure, "the client can't check our key's signatures"));
        }
        let alpn = config.choose_alpn(offer.alpn.as_ref())?;
        self.server_name = offer.server_name.clone();
        let mut transcript = Transcript::starting_with(&first_hello);
        let chosen_key_share = offer.key_shares.iter().find(|(group, _)| SUPPORTED_GROUPS.contains(group)).cloned();
        let (offer, (group, client_share), sent_hello_retry_request) = match chosen_key_share {
            Some(key_share) => (offer, key_share, false),
            None => {
                let (offer, key_share) = self.request_hello_retry(offer, suite, &mut transcript)?;
                (offer, key_share, true)
            }
        };
        let (secret, public) = EphemeralSecret::generate(group).expect("supported groups can be generated");
        let shared_secret = secret.agree(&client_share)?;
        self.key_exchange_group = group;
        self.suite = Some(suite);
        let hello = server_hello(&random(), &offer.session_id, suite.id, ServerHelloKeyShare::Chosen(group, &public));
        self.send_handshake(&hello)?;
        transcript.add(&hello);
        self.is_change_cipher_spec_pending = !offer.session_id.is_empty() && !sent_hello_retry_request;
        let hash = suite.hash;
        let schedule = KeySchedule::without_psk(hash, &shared_secret);
        let handshake_secrets = schedule.handshake_traffic_secrets(&transcript.hash(hash));
        self.write_keys = Some(TrafficKeys::new(suite, handshake_secrets.server.clone()));

        let mut flight = Vec::new();
        let mut add_to_flight = |message: Vec<u8>, transcript: &mut Transcript| {
            transcript.add(&message);
            flight.extend_from_slice(&message);
        };
        add_to_flight(encrypted_extensions(alpn.as_deref()), &mut transcript);
        add_to_flight(certificate_message(&[], &config.certificate.chain), &mut transcript);
        let content = certificate_verify_content(Role::Server, &transcript.hash(hash));
        add_to_flight(certificate_verify_message(scheme, &config.certificate.key.sign(&content)), &mut transcript);
        let verify_data = schedule.finished_verify_data(&handshake_secrets.server, &transcript.hash(hash));
        add_to_flight(handshake_message(FINISHED, &verify_data), &mut transcript);
        self.send_handshake(&flight)?;
        self.alpn = alpn;
        let application_secrets = schedule.application_traffic_secrets(&transcript.hash(hash));

        self.read_keys = Some(TrafficKeys::new(suite, handshake_secrets.client.clone()));
        let finished = self.expect_handshake_message(FINISHED, "the client's Finished")?;
        let expected = schedule.finished_verify_data(&handshake_secrets.client, &transcript.hash(hash));
        if !constant_time::equal(&expected, handshake_body(&finished)) {
            return Err(Error::protocol(Alert::DecryptError, "the client's Finished is wrong"));
        }
        self.check_key_change_boundary()?;
        self.read_keys = Some(TrafficKeys::new(suite, application_secrets.client.clone()));
        self.write_keys = Some(TrafficKeys::new(suite, application_secrets.server.clone()));
        self.is_handshaking = false;
        Ok(())
    }

    fn request_hello_retry(&mut self, offer: ClientOffer, suite: Suite, transcript: &mut Transcript) -> Result<(ClientOffer, (u16, Vec<u8>)), Error> {
        let Some(group) = SUPPORTED_GROUPS.iter().copied().find(|group| offer.groups.contains(group)) else {
            return Err(Error::protocol(Alert::HandshakeFailure, "no key exchange group in common"));
        };
        let hello_retry_request = server_hello(&HELLO_RETRY_REQUEST_RANDOM, &offer.session_id, suite.id, ServerHelloKeyShare::RetryWith(group));
        transcript.replace_first_client_hello(suite.hash);
        transcript.add(&hello_retry_request);
        self.send_handshake(&hello_retry_request)?;
        if !offer.session_id.is_empty() {
            self.send_compatibility_change_cipher_spec()?;
        }
        let (second_hello, retried) = self.receive_client_hello("a second ClientHello")?;
        let follows_retry_request = retried.key_shares.len() == 1 && retried.key_shares[0].0 == group && retried.session_id == offer.session_id && retried.suites.contains(&suite.id);
        if !follows_retry_request {
            return Err(illegal_parameter("the second ClientHello doesn't follow the HelloRetryRequest"));
        }
        transcript.add(&second_hello);
        let key_share = retried.key_shares[0].clone();
        Ok((retried, key_share))
    }
}
