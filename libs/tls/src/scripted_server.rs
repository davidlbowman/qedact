use crate::codec::{handshake_body, handshake_message, Reader};
use crate::handshake::*;
use crate::keys::{CertifiedKey, SigningKey, ECDSA_P256_SHA256};
use crate::pem;
use crate::record::{TlsStream, APPLICATION_DATA, HANDSHAKE};
use crate::server::{encrypted_extensions, server_hello, ServerConfig, ServerHelloKeyShare};
use crate::suite::{KeySchedule, Suite, TrafficKeys, TLS_AES_128_GCM_SHA256};
use crate::verify::RootStore;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

pub const ROOT: &str = include_str!("testdata/root.pem");
pub const CHAIN: &str = include_str!("testdata/chain.pem");
pub const LEAF_KEY: &str = include_str!("testdata/leaf.key.pem");
pub const UNIX_TIME_2026_12_21: i64 = 1798243200;
const MAX_RECORD_PAYLOAD: usize = 1 << 14;
pub const RECORD_HEADER_LENGTH: usize = 5;

pub struct ScriptedPeer {
    sent_by_peer: Cursor<Vec<u8>>,
    pub written: Vec<u8>,
}

impl ScriptedPeer {
    pub fn sending(bytes: Vec<u8>) -> ScriptedPeer {
        ScriptedPeer { sent_by_peer: Cursor::new(bytes), written: Vec::new() }
    }
}

impl Read for ScriptedPeer {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.sent_by_peer.read(buffer)
    }
}

impl Write for ScriptedPeer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub struct ReactivePeer<Respond: FnMut(&[u8]) -> Vec<u8>> {
    from_client: Vec<u8>,
    to_client: Option<Cursor<Vec<u8>>>,
    respond: Respond,
}

impl<Respond: FnMut(&[u8]) -> Vec<u8>> ReactivePeer<Respond> {
    pub fn new(respond: Respond) -> ReactivePeer<Respond> {
        ReactivePeer { from_client: Vec::new(), to_client: None, respond }
    }
}

impl<Respond: FnMut(&[u8]) -> Vec<u8>> Read for ReactivePeer<Respond> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.to_client.is_none() {
            let response = (self.respond)(&self.from_client);
            self.to_client = Some(Cursor::new(response));
        }
        self.to_client.as_mut().expect("the response is built on the first read").read(buffer)
    }
}

impl<Respond: FnMut(&[u8]) -> Vec<u8>> Write for ReactivePeer<Respond> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.from_client.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn roots(bundles: &[&str]) -> Arc<RootStore> {
    let mut store = RootStore::new();
    for bundle in bundles {
        store.add_pem(bundle).unwrap();
    }
    Arc::new(store)
}

pub fn server_config(chain: &str, key: &str) -> ServerConfig {
    ServerConfig::new(CertifiedKey { chain: pem::certificates(chain).unwrap(), key: SigningKey::from_pem(key).unwrap() })
}

pub fn client_with_application_keys(sent_by_server: Vec<u8>, read_secret: &[u8], write_secret: &[u8]) -> TlsStream<ScriptedPeer> {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let mut client = TlsStream::new(ScriptedPeer::sending(sent_by_server), Role::Client);
    client.is_change_cipher_spec_pending = false;
    client.change_traffic_keys(suite, read_secret, write_secret).unwrap();
    client.is_handshaking = false;
    client
}

pub struct ClientHelloSeen {
    pub message: Vec<u8>,
    pub session_id: Vec<u8>,
    pub x25519_share: Vec<u8>,
}

pub fn whole_message_body(message: &[u8]) -> &[u8] {
    assert!(message.len() >= 4);
    handshake_body(message)
}

pub fn first_client_hello(from_client: &[u8]) -> ClientHelloSeen {
    let length = u16::from_be_bytes([from_client[3], from_client[4]]) as usize;
    let message = from_client[RECORD_HEADER_LENGTH..RECORD_HEADER_LENGTH + length].to_vec();
    let mut reader = Reader::new(whole_message_body(&message));
    reader.u16().unwrap();
    reader.bytes(RANDOM_LENGTH).unwrap();
    let session_id = reader.vector(1).unwrap().to_vec();
    reader.vector(2).unwrap();
    reader.vector(1).unwrap();
    let extensions = Extensions::read(&mut reader).unwrap();
    let mut shares = Reader::new(extensions.get(EXTENSION_KEY_SHARE).unwrap()).vector_reader(2).unwrap();
    let mut x25519_share = Vec::new();
    while !shares.is_empty() {
        let group = shares.u16().unwrap();
        let share = shares.vector(2).unwrap();
        if group == X25519 {
            x25519_share = share.to_vec();
        }
    }
    ClientHelloSeen { message, session_id, x25519_share }
}

pub fn plaintext_records(content_type: u8, payload: &[u8]) -> Vec<u8> {
    let mut records = Vec::new();
    for fragment in payload.chunks(MAX_RECORD_PAYLOAD) {
        records.push(content_type);
        records.extend_from_slice(&[3, 3]);
        records.extend_from_slice(&(fragment.len() as u16).to_be_bytes());
        records.extend_from_slice(fragment);
    }
    records
}

pub fn sealed_records(keys: &mut TrafficKeys, content_type: u8, payload: &[u8]) -> Vec<u8> {
    let mut records = Vec::new();
    for fragment in payload.chunks(MAX_RECORD_PAYLOAD) {
        let mut inner_plaintext = fragment.to_vec();
        inner_plaintext.push(content_type);
        let length = (inner_plaintext.len() + 16) as u16;
        let header = [APPLICATION_DATA, 3, 3, (length >> 8) as u8, length as u8];
        records.extend_from_slice(&header);
        records.extend(keys.seal(&header, &inner_plaintext));
    }
    records
}

pub struct FlightEdits<'a> {
    pub before_signing: &'a mut dyn FnMut(&mut Vec<Vec<u8>>),
    pub after_signing: &'a mut dyn FnMut(&mut Vec<Vec<u8>>),
}

pub fn leave_unchanged(_: &mut Vec<Vec<u8>>) {}

pub fn honest_server_response(from_client: &[u8], edits: FlightEdits) -> Vec<u8> {
    let client_hello = first_client_hello(from_client);
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let (secret, public) = EphemeralSecret::generate(X25519).unwrap();
    let shared_secret = secret.agree(&client_hello.x25519_share).unwrap();
    let hello = server_hello(&random(), &client_hello.session_id, suite.id, ServerHelloKeyShare::Chosen(X25519, &public));
    let mut transcript = Transcript::starting_with(&client_hello.message);
    transcript.add(&hello);
    let schedule = KeySchedule::without_psk(suite.hash, &shared_secret);
    let handshake_secrets = schedule.handshake_traffic_secrets(&transcript.hash(suite.hash));
    let mut server_keys = TrafficKeys::new(suite, handshake_secrets.server.clone());

    let signing_key = SigningKey::from_pem(LEAF_KEY).unwrap();
    let mut messages = vec![encrypted_extensions(None), certificate_message(&[], &pem::certificates(CHAIN).unwrap())];
    (edits.before_signing)(&mut messages);
    for message in &messages {
        transcript.add(message);
    }
    let content = certificate_verify_content(Role::Server, &transcript.hash(suite.hash));
    let certificate_verify = certificate_verify_message(ECDSA_P256_SHA256, &signing_key.sign(&content));
    transcript.add(&certificate_verify);
    let finished = handshake_message(FINISHED, &schedule.finished_verify_data(&handshake_secrets.server, &transcript.hash(suite.hash)));
    messages.push(certificate_verify);
    messages.push(finished);
    (edits.after_signing)(&mut messages);

    let mut response = plaintext_records(HANDSHAKE, &hello);
    response.extend(sealed_records(&mut server_keys, HANDSHAKE, &messages.concat()));
    response
}
