use crate::codec::{handshake_body, handshake_message, Writer};
use crate::der::{self, DerReader};
use crate::error::{Alert, Error};
use crate::handshake::*;
use crate::keys::{CertifiedKey, SigningKey, RSA_PSS_RSAE_SHA256};
use crate::pem;
use crate::record::{TlsStream, HANDSHAKE};
use crate::server::ServerConfig;
use crate::suite::*;
use crate::verify::{self, dns_name_matches, RootStore};
use crate::x509::{self, Certificate};
use crate::ClientConfig;
use crypto::sha2::Hash;
use std::io::{Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const RFC8448_SIMPLE_TRACE: &str = include_str!("rfc8448_simple.txt");
const ROOT: &str = include_str!("testdata/root.pem");
const CHAIN: &str = include_str!("testdata/chain.pem");
const LEAF_KEY: &str = include_str!("testdata/leaf.key.pem");
const ED25519_CHAIN: &str = include_str!("testdata/ed_chain.pem");
const ED25519_KEY: &str = include_str!("testdata/ed.key.pem");
const EXPIRED_CHAIN: &str = include_str!("testdata/expired_chain.pem");
const RSA_ROOT: &str = include_str!("testdata/rsa_root.pem");
const UNIX_TIME_2026_12_21: i64 = 1798243200;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(20);

fn trace_field(step: &str, field: &str, occurrence: usize) -> Vec<u8> {
    RFC8448_SIMPLE_TRACE
        .lines()
        .map(|line| line.split('|').collect::<Vec<&str>>())
        .filter(|columns| columns[0].contains(step) && columns[1] == field)
        .nth(occurrence)
        .map(|columns| hex::decode(columns[2]).unwrap_or_default())
        .unwrap_or_else(|| panic!("no {step} {field}"))
}

fn assert_bytes_eq(actual: &[u8], expected: &[u8]) {
    assert_eq!(hex::encode(actual), hex::encode(expected));
}

fn assert_matches_trace(actual: &[u8], step: &str, field: &str, occurrence: usize) {
    assert_bytes_eq(actual, &trace_field(step, field, occurrence));
}

struct ScriptedPeer {
    sent_by_peer: Cursor<Vec<u8>>,
    written: Vec<u8>,
}

impl ScriptedPeer {
    fn sending(bytes: Vec<u8>) -> ScriptedPeer {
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

fn split_handshake_messages(mut flight: &[u8]) -> Vec<Vec<u8>> {
    let mut messages = Vec::new();
    while !flight.is_empty() {
        let (_, end) = frame::handshake(flight).unwrap();
        messages.push(flight[..end].to_vec());
        flight = &flight[end..];
    }
    messages
}

fn rsa_key_of_1024_bit_certificate(encoding: &[u8]) -> crypto::rsa::RsaPublicKey {
    let mut to_be_signed = DerReader::new(encoding).sequence().unwrap().sequence().unwrap();
    to_be_signed.expect(der::context_specific_constructed(0)).unwrap();
    for _serial_signature_issuer_validity_subject in 0..5 {
        to_be_signed.element().unwrap();
    }
    let mut subject_public_key_info = to_be_signed.sequence().unwrap();
    subject_public_key_info.sequence().unwrap();
    let key = der::octet_aligned_bit_string(subject_public_key_info.expect(der::BIT_STRING).unwrap()).unwrap();
    let mut fields = DerReader::new(key).sequence().unwrap();
    let modulus = der::unsigned_magnitude(fields.expect(der::INTEGER).unwrap()).unwrap();
    let exponent = der::unsigned_magnitude(fields.expect(der::INTEGER).unwrap()).unwrap();
    crypto::rsa::RsaPublicKey::new(modulus, exponent).unwrap()
}

#[test]
fn key_schedule_and_server_flight_match_rfc8448() {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let hash = suite.hash;
    let client_private: [u8; 32] = trace_field("client create an ephemeral", "private key", 0).try_into().unwrap();
    let server_public: [u8; 32] = trace_field("server create an ephemeral", "public key", 0).try_into().unwrap();
    assert_matches_trace(&crypto::curve25519::x25519_base(&client_private), "client create an ephemeral", "public key", 0);
    let shared_secret = crypto::curve25519::x25519(&client_private, &server_public);
    assert_matches_trace(&shared_secret, "server extract secret \"handshake\"", "IKM", 0);

    let schedule = KeySchedule::without_psk(hash, &shared_secret);
    assert_matches_trace(&schedule.handshake_secret, "server extract secret \"handshake\"", "secret", 0);
    assert_matches_trace(&schedule.master_secret, "server extract secret \"master\"", "secret", 0);

    let mut transcript = Transcript::starting_with(&trace_field("client construct a ClientHello", "ClientHello", 0));
    transcript.add(&trace_field("server construct a ServerHello", "ServerHello", 0));
    assert_matches_trace(&transcript.hash(hash), "c hs traffic", "hash", 0);
    let handshake_secrets = schedule.handshake_traffic_secrets(&transcript.hash(hash));
    assert_matches_trace(&handshake_secrets.client, "c hs traffic", "expanded", 0);
    assert_matches_trace(&handshake_secrets.server, "s hs traffic", "expanded", 0);

    let mut server_keys = TrafficKeys::new(suite, handshake_secrets.server.clone());
    assert_matches_trace(&server_keys.iv, "server derive write traffic keys for handshake", "iv expanded", 0);
    let client_keys = TrafficKeys::new(suite, handshake_secrets.client.clone());
    assert_matches_trace(&client_keys.iv, "server derive read traffic keys for handshake", "iv expanded", 0);

    let record = trace_field("server send handshake record", "complete record", 1);
    let flight = trace_field("server send handshake record", "payload", 1);
    let inner_plaintext = server_keys.open(&record[..5], &record[5..]).unwrap();
    let (content_type, plaintext) = inner_plaintext.split_last().unwrap();
    assert_bytes_eq(plaintext, &flight);
    assert_eq!(*content_type, HANDSHAKE);

    let messages = split_handshake_messages(&flight);
    let message_types: Vec<u8> = messages.iter().map(|message| message[0]).collect();
    assert_eq!(message_types, vec![ENCRYPTED_EXTENSIONS, CERTIFICATE, CERTIFICATE_VERIFY, FINISHED]);
    assert_matches_trace(&messages[0], "EncryptedExtensions", "EncryptedExtensions", 0);

    transcript.add(&messages[0]);
    transcript.add(&messages[1]);
    let certificate = read_certificate(handshake_body(&messages[1])).unwrap();
    let certificate_verify = read_certificate_verify(handshake_body(&messages[2])).unwrap();
    assert_eq!(certificate_verify.scheme, RSA_PSS_RSAE_SHA256);
    let server_key = rsa_key_of_1024_bit_certificate(&certificate.chain[0]);
    let signed_by_server = certificate_verify_content(Role::Server, &transcript.hash(hash));
    let signed_by_client = certificate_verify_content(Role::Client, &transcript.hash(hash));
    assert!(server_key.verify_pss(Hash::Sha256, &signed_by_server, &certificate_verify.signature, 32));
    assert!(!server_key.verify_pss(Hash::Sha256, &signed_by_client, &certificate_verify.signature, 32));
    transcript.add(&messages[2]);

    let server_finished = schedule.finished_verify_data(&handshake_secrets.server, &transcript.hash(hash));
    assert_matches_trace(&server_finished, "server calculate finished", "finished", 0);
    assert_bytes_eq(handshake_body(&messages[3]), &server_finished);
    transcript.add(&messages[3]);
    assert_matches_trace(&transcript.hash(hash), "c ap traffic", "hash", 0);
    let application_secrets = schedule.application_traffic_secrets(&transcript.hash(hash));
    assert_matches_trace(&application_secrets.client, "c ap traffic", "expanded", 0);
    assert_matches_trace(&application_secrets.server, "s ap traffic", "expanded", 0);

    let client_finished = schedule.finished_verify_data(&handshake_secrets.client, &transcript.hash(hash));
    assert_matches_trace(&client_finished, "client calculate finished", "finished", 0);
    let mut client = TlsStream::new(ScriptedPeer::sending(Vec::new()), Role::Client);
    client.is_change_cipher_spec_pending = false;
    client.write_keys = Some(client_keys);
    client.send_handshake(&handshake_message(FINISHED, &client_finished)).unwrap();
    assert_matches_trace(&client.get_ref().written, "client send handshake record", "complete record", 1);
}

fn client_with_application_keys(sent_by_server: Vec<u8>) -> TlsStream<ScriptedPeer> {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let mut client = TlsStream::new(ScriptedPeer::sending(sent_by_server), Role::Client);
    client.is_change_cipher_spec_pending = false;
    client.read_keys = Some(TrafficKeys::new(suite, trace_field("s ap traffic", "expanded", 0)));
    client.write_keys = Some(TrafficKeys::new(suite, trace_field("c ap traffic", "expanded", 0)));
    client.is_handshaking = false;
    client
}

#[test]
fn application_records_match_rfc8448() {
    let mut sent_by_server = trace_field("server send handshake record", "complete record", 2);
    sent_by_server.extend(trace_field("server send application_data record", "complete record", 0));
    sent_by_server.extend(trace_field("server send alert record", "complete record", 0));
    let mut client = client_with_application_keys(sent_by_server);
    let mut received = Vec::new();
    client.read_to_end(&mut received).unwrap();
    assert_matches_trace(&received, "server send application_data record", "payload", 0);
    client.write_all(&trace_field("client send application_data record", "payload", 0)).unwrap();
    client.close().unwrap();
    let mut expected = trace_field("client send application_data record", "complete record", 0);
    expected.extend(trace_field("client send alert record", "complete record", 0));
    assert_bytes_eq(&client.get_ref().written, &expected);
}

fn fatal_error_after_reading(sent_by_server: Vec<u8>) -> TlsStream<ScriptedPeer> {
    let mut client = client_with_application_keys(sent_by_server);
    assert!(client.read(&mut [0u8; 100]).is_err());
    client
}

#[test]
fn bad_records_fail_the_connection_with_the_right_alert() {
    let mut truncated = trace_field("server send handshake record", "complete record", 2);
    truncated.truncate(truncated.len() - 3);
    assert!(matches!(fatal_error_after_reading(truncated).fatal_error, Some(Error::Protocol(Alert::DecodeError, _))));

    let longer_than_max_ciphertext = vec![23, 3, 3, 0x41, 0x01, 0];
    assert!(matches!(fatal_error_after_reading(longer_than_max_ciphertext).fatal_error, Some(Error::Protocol(Alert::RecordOverflow, _))));

    let mut tampered = trace_field("server send handshake record", "complete record", 2);
    tampered[20] ^= 1;
    let client = fatal_error_after_reading(tampered);
    assert!(matches!(client.fatal_error, Some(Error::Protocol(Alert::BadRecordMac, _))));
    assert!(!client.get_ref().written.is_empty(), "the peer is sent an alert");

    let plaintext_after_keys = vec![22, 3, 3, 0, 4, 1, 0, 0, 0];
    assert!(matches!(fatal_error_after_reading(plaintext_after_keys).fatal_error, Some(Error::Protocol(Alert::UnexpectedMessage, _))));
}

fn roots(bundles: &[&str]) -> Arc<RootStore> {
    let mut store = RootStore::new();
    for bundle in bundles {
        store.add_pem(bundle).unwrap();
    }
    Arc::new(store)
}

fn parsed_chain(bundle: &str) -> Vec<Certificate> {
    pem::certificates(bundle).unwrap().iter().map(|encoding| Certificate::parse(encoding).unwrap()).collect()
}

fn verify_for_server(chain: &[Certificate], roots: &RootStore, time: i64) -> Result<(), Error> {
    verify::verify_chain(chain, roots, time, x509::OID_SERVER_AUTH).map(|_| ())
}

#[test]
fn chains_verify_only_to_trusted_roots_within_their_validity_and_purpose() {
    let store = roots(&[ROOT]);
    let chain = parsed_chain(CHAIN);
    assert_eq!(verify::verify_chain(&chain, &store, UNIX_TIME_2026_12_21, x509::OID_SERVER_AUTH).unwrap().len(), 3);
    for name in ["localhost", "a.test.example", "127.0.0.1"] {
        verify::verify_name(&chain[0], name).unwrap();
    }
    for name in ["b.a.test.example", "127.0.0.2", "example.com"] {
        assert!(matches!(verify::verify_name(&chain[0], name), Err(Error::WrongName(_))));
    }
    assert!(verify_for_server(&chain[..1], &store, UNIX_TIME_2026_12_21).is_err(), "no path without the intermediate");
    assert!(matches!(verify_for_server(&parsed_chain(EXPIRED_CHAIN), &store, UNIX_TIME_2026_12_21), Err(Error::Expired(_))));
    assert!(matches!(verify_for_server(&chain, &store, 1600000000), Err(Error::Expired(_))), "not yet valid");
    let impostor_intermediate = parsed_chain(include_str!("testdata/untrusted_chain.pem"));
    assert!(verify_for_server(&impostor_intermediate, &store, UNIX_TIME_2026_12_21).is_err());

    let mut bad_signature = chain.clone();
    let near_the_end = bad_signature[0].signature.len() - 5;
    bad_signature[0].signature[near_the_end] ^= 1;
    assert!(verify_for_server(&bad_signature, &store, UNIX_TIME_2026_12_21).is_err());

    let client_certificate = parsed_chain(include_str!("testdata/client.pem"));
    assert!(verify_for_server(&client_certificate, &store, UNIX_TIME_2026_12_21).is_err());
    verify::verify_chain(&client_certificate, &store, UNIX_TIME_2026_12_21, x509::OID_CLIENT_AUTH).unwrap();

    verify_for_server(&parsed_chain(ED25519_CHAIN), &store, UNIX_TIME_2026_12_21).unwrap();
    let rsa_and_p384_roots = roots(&[RSA_ROOT, include_str!("testdata/p384_root.pem")]);
    for leaf in [include_str!("testdata/rsa_leaf.pem"), include_str!("testdata/rsa_pss_leaf.pem"), include_str!("testdata/p384_leaf.pem")] {
        verify_for_server(&parsed_chain(leaf), &rsa_and_p384_roots, UNIX_TIME_2026_12_21).unwrap();
    }
}

#[test]
fn wildcards_match_exactly_one_leftmost_label() {
    assert!(dns_name_matches("*.example.com", "a.example.com"));
    assert!(!dns_name_matches("*.example.com", "example.com"));
    assert!(!dns_name_matches("*.example.com", "a.b.example.com"));
    assert!(!dns_name_matches("*.com", "example.com"));
    assert!(!dns_name_matches("a*.example.com", "ab.example.com"));
    assert!(dns_name_matches("example.com", "example.com."));
    assert!(dns_name_matches("Example.COM", "example.com"));
    assert!(!dns_name_matches("", "example.com"));
}

#[test]
fn utc_and_generalized_times_parse_to_unix_seconds() {
    assert_eq!(x509::parse_time(der::UTC_TIME, b"700101000000Z").unwrap(), 0);
    assert_eq!(x509::parse_time(der::GENERALIZED_TIME, b"20380119031408Z").unwrap(), 2147483648);
    assert_eq!(x509::parse_time(der::UTC_TIME, b"491231235959Z").unwrap(), 2524607999);
    assert!(x509::parse_time(der::UTC_TIME, b"491231235959").is_err());
}

#[test]
fn pkcs8_and_sec1_keys_load_and_sign_for_their_certificates() {
    let pkcs8 = SigningKey::from_pem(LEAF_KEY).unwrap();
    let sec1 = SigningKey::from_pem(include_str!("testdata/leaf.sec1.pem")).unwrap();
    assert_eq!(pkcs8.public_bytes(), sec1.public_bytes());
    let leaf = &parsed_chain(CHAIN)[0];
    assert!(leaf.public_key.verifies_certificate_verify(pkcs8.scheme(), b"hello", &pkcs8.sign(b"hello")));
    let ed25519 = SigningKey::from_pem(ED25519_KEY).unwrap();
    let ed25519_leaf = &parsed_chain(ED25519_CHAIN)[0];
    assert!(ed25519_leaf.public_key.verifies_certificate_verify(ed25519.scheme(), b"hi", &ed25519.sign(b"hi")));
}

#[test]
fn base64_round_trips() {
    assert_eq!(pem::base64_decode(&pem::base64_encode(b"abcde")).unwrap(), b"abcde".to_vec());
}

fn plaintext_handshake_record(record_version_minor: u8, message: Vec<u8>) -> Vec<u8> {
    let mut record = vec![HANDSHAKE, 3, record_version_minor];
    record.extend_from_slice(&(message.len() as u16).to_be_bytes());
    record.extend(message);
    record
}

fn tls12_server_hello(with_downgrade_sentinel: bool) -> Vec<u8> {
    let mut random = [7u8; RANDOM_LENGTH];
    if with_downgrade_sentinel {
        random[RANDOM_LENGTH - 8..].copy_from_slice(&DOWNGRADE_SENTINEL_TLS12);
    }
    let mut writer = Writer::new();
    writer.u16(LEGACY_VERSION).bytes(&random).vector(1, &[]).u16(0xc02f).u8(0).vector(2, &[]);
    plaintext_handshake_record(3, handshake_message(SERVER_HELLO, &writer.finish()))
}

#[test]
fn clients_refuse_downgrades_and_old_servers() {
    let config = ClientConfig::new(roots(&[ROOT]));
    let error = TlsStream::connect(ScriptedPeer::sending(tls12_server_hello(true)), "localhost", &config).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::IllegalParameter, _)), "{error}");
    let error = TlsStream::connect(ScriptedPeer::sending(tls12_server_hello(false)), "localhost", &config).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::ProtocolVersion, _)), "{error}");
}

#[test]
fn servers_refuse_clients_without_tls13() {
    let mut writer = Writer::new();
    writer.u16(LEGACY_VERSION).bytes(&[1u8; RANDOM_LENGTH]).vector(1, &[]).begin_vector(2).u16(0xc02f).end_vector().vector(1, &[0]);
    let tls12_client_hello = plaintext_handshake_record(1, handshake_message(CLIENT_HELLO, &writer.finish()));
    let error = TlsStream::accept(ScriptedPeer::sending(tls12_client_hello), &server_config(CHAIN, LEAF_KEY)).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::ProtocolVersion, _)), "{error}");
}

fn server_config(chain: &str, key: &str) -> ServerConfig {
    ServerConfig::new(CertifiedKey { chain: pem::certificates(chain).unwrap(), key: SigningKey::from_pem(key).unwrap() })
}

type Handshake = Result<TlsStream<TcpStream>, Error>;

fn loopback_listener() -> (TcpListener, std::net::SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

fn connect_with_timeout(address: std::net::SocketAddr) -> TcpStream {
    let socket = TcpStream::connect(address).unwrap();
    socket.set_read_timeout(Some(SOCKET_TIMEOUT)).unwrap();
    socket
}

fn handshake_and_echo(server: ServerConfig, client: ClientConfig, host: &str) -> (Handshake, Handshake) {
    let (listener, address) = loopback_listener();
    let server_thread = std::thread::spawn(move || -> Handshake {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(SOCKET_TIMEOUT)).unwrap();
        let mut stream = TlsStream::accept(socket, &server)?;
        let mut greeting = [0u8; 5];
        if stream.read_exact(&mut greeting).is_ok() {
            let _ = stream.write_all(&greeting);
            let _ = stream.write_all(b" back");
        }
        let _ = stream.close();
        Ok(stream)
    });
    let mut client_side = TlsStream::connect(connect_with_timeout(address), host, &client);
    if let Ok(stream) = client_side.as_mut() {
        stream.write_all(b"hello").unwrap();
        let mut echoed = Vec::new();
        stream.read_to_end(&mut echoed).unwrap();
        assert_eq!(echoed, b"hello back".to_vec());
    }
    (client_side, server_thread.join().unwrap())
}

#[test]
fn every_suite_and_group_handshakes_over_loopback() {
    for suite in DEFAULT_SUITES {
        for group in SUPPORTED_GROUPS {
            let mut client = ClientConfig::new(roots(&[ROOT]));
            client.suites = vec![suite];
            client.key_share_groups = vec![group];
            client.alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            let mut server = server_config(CHAIN, LEAF_KEY);
            server.alpn = vec![b"http/1.1".to_vec()];
            let (client_side, server_side) = handshake_and_echo(server, client, "localhost");
            let client_side = client_side.unwrap();
            assert_eq!(client_side.cipher_suite(), Suite::from_id(suite).map(|suite| suite.name));
            assert_eq!(client_side.key_exchange_group(), group);
            assert_eq!(client_side.alpn(), Some(&b"http/1.1"[..]));
            assert_eq!(server_side.unwrap().server_name(), Some("localhost"));
        }
    }
    let (client_side, _) = handshake_and_echo(server_config(ED25519_CHAIN, ED25519_KEY), ClientConfig::new(roots(&[ROOT])), "localhost");
    client_side.unwrap();
}

#[test]
fn a_client_without_key_shares_gets_a_hello_retry_request_for_x25519() {
    let mut client = ClientConfig::new(roots(&[ROOT]));
    client.key_share_groups = vec![];
    let (client_side, _) = handshake_and_echo(server_config(CHAIN, LEAF_KEY), client, "localhost");
    assert_eq!(client_side.unwrap().key_exchange_group(), X25519);
}

#[test]
fn bad_certificates_keys_and_alpn_fail_the_handshake() {
    let trusting_root = || ClientConfig::new(roots(&[ROOT]));
    let (client_side, server_side) = handshake_and_echo(server_config(EXPIRED_CHAIN, LEAF_KEY), trusting_root(), "localhost");
    assert!(matches!(client_side.err().unwrap(), Error::Expired(_)));
    assert!(matches!(server_side.err().unwrap(), Error::PeerAlert(Alert::CertificateExpired)));
    let (client_side, _) = handshake_and_echo(server_config(CHAIN, LEAF_KEY), trusting_root(), "other.example");
    assert!(matches!(client_side.err().unwrap(), Error::WrongName(_)));
    let (client_side, _) = handshake_and_echo(server_config(CHAIN, LEAF_KEY), ClientConfig::new(roots(&[RSA_ROOT])), "localhost");
    assert!(matches!(client_side.err().unwrap(), Error::UnknownIssuer(_)));
    let mismatched_key = server_config(CHAIN, include_str!("testdata/client.key.pem"));
    let (client_side, _) = handshake_and_echo(mismatched_key, trusting_root(), "localhost");
    assert!(matches!(client_side.err().unwrap(), Error::Protocol(Alert::DecryptError, _)));
    let mut client_wanting_h2 = trusting_root();
    client_wanting_h2.alpn = vec![b"h2".to_vec()];
    let mut server_speaking_http1 = server_config(CHAIN, LEAF_KEY);
    server_speaking_http1.alpn = vec![b"http/1.1".to_vec()];
    let (client_side, _) = handshake_and_echo(server_speaking_http1, client_wanting_h2, "localhost");
    assert!(matches!(client_side.err().unwrap(), Error::PeerAlert(Alert::NoApplicationProtocol)));
}

#[test]
fn key_updates_requested_by_the_client_move_both_directions_on() {
    let (listener, address) = loopback_listener();
    let server = server_config(CHAIN, LEAF_KEY);
    let server_thread = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut stream = TlsStream::accept(socket, &server).unwrap();
        let mut message = [0u8; 3];
        for _ in 0..3 {
            stream.read_exact(&mut message).unwrap();
            stream.write_all(&message).unwrap();
        }
    });
    let mut client = TlsStream::connect(TcpStream::connect(address).unwrap(), "localhost", &ClientConfig::new(roots(&[ROOT]))).unwrap();
    let mut echoed = [0u8; 3];
    for round in 0..3u8 {
        client.update_write_keys(true).unwrap();
        client.write_all(&[round; 3]).unwrap();
        client.read_exact(&mut echoed).unwrap();
        assert_eq!(echoed, [round; 3]);
    }
    server_thread.join().unwrap();
}

#[test]
fn split_halves_read_and_write_from_two_threads_and_answer_key_updates() {
    let (listener, address) = loopback_listener();
    let server = server_config(CHAIN, LEAF_KEY);
    let server_thread = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let (mut reader, mut writer) = TlsStream::accept(socket, &server).unwrap().split().unwrap();
        let (forward_to_writer, messages_to_echo) = std::sync::mpsc::channel::<Vec<u8>>();
        let reading_thread = std::thread::spawn(move || {
            let mut message = [0u8; 4];
            while reader.read_exact(&mut message).is_ok() {
                if forward_to_writer.send(message.to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut echoed_count = 0;
        while let Ok(message) = messages_to_echo.recv() {
            writer.write_all(&message).unwrap();
            echoed_count += 1;
            if echoed_count == 2 {
                writer.update_keys(false).unwrap();
            }
            if echoed_count == 4 {
                break;
            }
        }
        writer.close();
        reading_thread.join().unwrap();
    });
    let mut client = TlsStream::connect(connect_with_timeout(address), "localhost", &ClientConfig::new(roots(&[ROOT]))).unwrap();
    let mut echoed = [0u8; 4];
    for round in 0..4u8 {
        if round == 1 {
            client.update_write_keys(true).unwrap();
        }
        client.write_all(&[round; 4]).unwrap();
        client.read_exact(&mut echoed).unwrap();
        assert_eq!(echoed, [round; 4]);
    }
    let mut after_close_notify = Vec::new();
    client.read_to_end(&mut after_close_notify).unwrap();
    assert!(after_close_notify.is_empty());
    let _ = client.close();
    server_thread.join().unwrap();
}
