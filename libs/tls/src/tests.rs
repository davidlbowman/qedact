use crate::codec::{handshake_message, Writer};
use crate::der::{self, DerReader};
use crate::error::{Alert, Error};
use crate::handshake::*;
use crate::keys::{CertifiedKey, PublicKey, SigningKey, RSA_PSS_RSAE_SHA256};
use crate::pem;
use crate::record::{TlsStream, HANDSHAKE, RECORD_HEADER_LENGTH};
use crate::scripted_server::{
    client_with_application_keys, first_client_hello, honest_server_response, leave_unchanged, plaintext_records, roots, server_config,
    whole_message_body, FlightEdits, ReactivePeer, ScriptedPeer, CHAIN, LEAF_KEY, ROOT, UNIX_TIME_2026_12_21,
};
use crate::server::ServerConfig;
use crate::suite::*;
use crate::verify::{self, dns_name_matches, RootStore};
use crate::x509::{self, Certificate};
use crate::ClientConfig;
use crypto::curve25519::Ed25519Key;
use crypto::sha2::Hash;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const RFC8448_SIMPLE_TRACE: &str = include_str!("rfc8448_simple.txt");
const ED25519_CHAIN: &str = include_str!("testdata/ed_chain.pem");
const ED25519_KEY: &str = include_str!("testdata/ed.key.pem");
const EXPIRED_CHAIN: &str = include_str!("testdata/expired_chain.pem");
const RSA_ROOT: &str = include_str!("testdata/rsa_root.pem");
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
    assert_matches_trace(&server_keys.initialization_vector, "server derive write traffic keys for handshake", "iv expanded", 0);
    let client_keys = TrafficKeys::new(suite, handshake_secrets.client.clone());
    assert_matches_trace(&client_keys.initialization_vector, "server derive read traffic keys for handshake", "iv expanded", 0);

    let record = trace_field("server send handshake record", "complete record", 1);
    let flight = trace_field("server send handshake record", "payload", 1);
    let inner_plaintext = server_keys.open(&record[..RECORD_HEADER_LENGTH], &record[RECORD_HEADER_LENGTH..]).unwrap();
    let (content_type, plaintext) = inner_plaintext.split_last().unwrap();
    assert_bytes_eq(plaintext, &flight);
    assert_eq!(*content_type, HANDSHAKE);

    let messages = split_handshake_messages(&flight);
    let message_types: Vec<u8> = messages.iter().map(|message| message[0]).collect();
    assert_eq!(message_types, vec![ENCRYPTED_EXTENSIONS, CERTIFICATE, CERTIFICATE_VERIFY, FINISHED]);
    assert_matches_trace(&messages[0], "EncryptedExtensions", "EncryptedExtensions", 0);

    transcript.add(&messages[0]);
    transcript.add(&messages[1]);
    let certificate = read_certificate(whole_message_body(&messages[1])).unwrap();
    let certificate_verify = read_certificate_verify(whole_message_body(&messages[2])).unwrap();
    assert_eq!(certificate_verify.scheme, RSA_PSS_RSAE_SHA256);
    let server_key = rsa_key_of_1024_bit_certificate(&certificate.chain[0]);
    let signed_by_server = certificate_verify_content(Role::Server, &transcript.hash(hash));
    let signed_by_client = certificate_verify_content(Role::Client, &transcript.hash(hash));
    assert!(server_key.verify_pss(Hash::Sha256, &signed_by_server, &certificate_verify.signature, 32));
    assert!(!server_key.verify_pss(Hash::Sha256, &signed_by_client, &certificate_verify.signature, 32));
    transcript.add(&messages[2]);

    let server_finished = schedule.finished_verify_data(&handshake_secrets.server, &transcript.hash(hash));
    assert_matches_trace(&server_finished, "server calculate finished", "finished", 0);
    assert_bytes_eq(whole_message_body(&messages[3]), &server_finished);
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

fn client_reading_the_trace(sent_by_server: Vec<u8>) -> TlsStream<ScriptedPeer> {
    client_with_application_keys(sent_by_server, &trace_field("s ap traffic", "expanded", 0), &trace_field("c ap traffic", "expanded", 0))
}

#[test]
fn application_records_match_rfc8448() {
    let mut sent_by_server = trace_field("server send handshake record", "complete record", 2);
    sent_by_server.extend(trace_field("server send application_data record", "complete record", 0));
    sent_by_server.extend(trace_field("server send alert record", "complete record", 0));
    let mut client = client_reading_the_trace(sent_by_server);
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
    let mut client = client_reading_the_trace(sent_by_server);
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

fn tls12_server_hello(with_downgrade_sentinel: bool) -> Vec<u8> {
    let mut random = [7u8; RANDOM_LENGTH];
    if with_downgrade_sentinel {
        random[RANDOM_LENGTH - 8..].copy_from_slice(&DOWNGRADE_SENTINEL_TLS12);
    }
    let mut writer = Writer::new();
    writer.u16(LEGACY_VERSION).bytes(&random).vector(1, &[]).u16(0xc02f).u8(0).vector(2, &[]);
    plaintext_records(HANDSHAKE, &handshake_message(SERVER_HELLO, &writer.finish()))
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
    let mut tls12_client_hello = plaintext_records(HANDSHAKE, &handshake_message(CLIENT_HELLO, &writer.finish()));
    let record_version_minor = &mut tls12_client_hello[2];
    *record_version_minor = 1;
    let error = TlsStream::accept(ScriptedPeer::sending(tls12_client_hello), &server_config(CHAIN, LEAF_KEY)).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::ProtocolVersion, _)), "{error}");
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

fn connect_to_scripted_server(respond: impl FnMut(&[u8]) -> Vec<u8>) -> Result<TlsStream<ReactivePeer<impl FnMut(&[u8]) -> Vec<u8>>>, Error> {
    TlsStream::connect(ReactivePeer::new(respond), "localhost", &ClientConfig::new(roots(&[ROOT])))
}

fn with_flight_edited_before_signing(edit: impl Fn(&mut Vec<Vec<u8>>)) -> impl FnMut(&[u8]) -> Vec<u8> {
    move |from_client| {
        let mut before_signing = |messages: &mut Vec<Vec<u8>>| edit(messages);
        honest_server_response(from_client, FlightEdits { before_signing: &mut before_signing, after_signing: &mut leave_unchanged })
    }
}

fn encrypted_extensions_with(extension_type: u16, data: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.begin_vector(2).u16(extension_type).vector(2, data).end_vector();
    handshake_message(ENCRYPTED_EXTENSIONS, &writer.finish())
}

#[test]
fn the_scripted_server_completes_a_handshake_when_it_changes_nothing() {
    connect_to_scripted_server(with_flight_edited_before_signing(leave_unchanged)).unwrap();
}

#[test]
fn clients_refuse_extensions_they_did_not_offer_in_encrypted_extensions() {
    const MAX_FRAGMENT_LENGTH: u16 = 1;
    let error = connect_to_scripted_server(with_flight_edited_before_signing(|messages| messages[0] = encrypted_extensions_with(MAX_FRAGMENT_LENGTH, &[2]))).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::UnsupportedExtension, _)), "{error}");
    let error = connect_to_scripted_server(with_flight_edited_before_signing(|messages| messages[0] = encrypted_extensions_with(EXTENSION_EARLY_DATA, &[]))).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::UnsupportedExtension, _)), "{error}");
    connect_to_scripted_server(with_flight_edited_before_signing(|messages| messages[0] = encrypted_extensions_with(EXTENSION_SERVER_NAME, &[]))).unwrap();
}

fn hello_retry_request_with_cookie(from_client: &[u8], cookie_extension_data: &[u8]) -> Vec<u8> {
    let client_hello = first_client_hello(from_client);
    let mut writer = Writer::new();
    writer.u16(LEGACY_VERSION).bytes(&HELLO_RETRY_REQUEST_RANDOM).vector(1, &client_hello.session_id).u16(TLS_AES_128_GCM_SHA256).u8(0);
    writer.begin_vector(2);
    writer.u16(EXTENSION_SUPPORTED_VERSIONS).begin_vector(2).u16(TLS13).end_vector();
    writer.u16(EXTENSION_KEY_SHARE).begin_vector(2).u16(SECP256R1).end_vector();
    writer.u16(EXTENSION_COOKIE).vector(2, cookie_extension_data);
    writer.end_vector();
    plaintext_records(HANDSHAKE, &handshake_message(SERVER_HELLO, &writer.finish()))
}

fn cookie_extension_data(cookie: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.vector(2, cookie);
    writer.finish()
}

#[test]
fn an_oversized_hello_retry_cookie_is_refused_instead_of_aborting_the_client() {
    const OTHER_RETRY_EXTENSIONS_LENGTH: usize = 12;
    const COOKIE_EXTENSION_OVERHEAD: usize = 6;
    let largest_cookie = vec![7u8; u16::MAX as usize - OTHER_RETRY_EXTENSIONS_LENGTH - COOKIE_EXTENSION_OVERHEAD];
    let error = connect_to_scripted_server(|from_client| hello_retry_request_with_cookie(from_client, &cookie_extension_data(&largest_cookie))).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::IllegalParameter, _)), "{error}");
}

#[test]
fn a_malformed_hello_retry_cookie_is_a_decode_error() {
    let mut trailing_byte = cookie_extension_data(b"cookie");
    trailing_byte.push(0);
    let error = connect_to_scripted_server(|from_client| hello_retry_request_with_cookie(from_client, &trailing_byte)).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::DecodeError, _)), "{error}");
    let error = connect_to_scripted_server(|from_client| hello_retry_request_with_cookie(from_client, &cookie_extension_data(b""))).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::DecodeError, _)), "{error}");
}

fn der(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u8(tag);
    if contents.len() < 128 {
        writer.u8(contents.len() as u8);
    } else {
        writer.u8(0x82).u16(contents.len() as u16);
    }
    writer.bytes(contents);
    writer.finish()
}

fn rsa_pss_sha256_identifier(salt_length_integer: &[u8]) -> Vec<u8> {
    let sha256 = der(der::SEQUENCE, &[der(der::OBJECT_IDENTIFIER, crate::keys::OID_SHA256), der(der::NULL, &[])].concat());
    let mask = der(der::SEQUENCE, &[der(der::OBJECT_IDENTIFIER, crate::keys::OID_MGF1), sha256.clone()].concat());
    let parameters = [
        der(der::context_specific_constructed(0), &sha256),
        der(der::context_specific_constructed(1), &mask),
        der(der::context_specific_constructed(2), &der(der::INTEGER, salt_length_integer)),
    ]
    .concat();
    [der(der::OBJECT_IDENTIFIER, crate::keys::OID_RSA_PSS), der(der::SEQUENCE, &parameters)].concat()
}

#[test]
fn an_rsa_pss_salt_length_near_two_to_the_64_is_refused_instead_of_overflowing() {
    let rsa_root = &parsed_chain(RSA_ROOT)[0];
    let modulus_size = 256;
    let signature = vec![0u8; modulus_size];
    let largest_salt = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    let error = rsa_root.public_key.verify_certificate_signature(&rsa_pss_sha256_identifier(&largest_salt), b"to be signed", &signature).err().unwrap();
    assert!(matches!(error, Error::BadCertificate(_)), "{error}");
    let error = rsa_root.public_key.verify_certificate_signature(&rsa_pss_sha256_identifier(&[32]), b"to be signed", &signature).err().unwrap();
    assert!(matches!(error, Error::BadCertificate(_)), "{error}");
}

fn self_signed_style_certificate(signer: &Ed25519Key, subject: &[u8], issuer: &[u8], serial: u8, is_certificate_authority: bool) -> Certificate {
    let to_be_signed = [subject, issuer, &[serial]].concat();
    Certificate {
        encoding: to_be_signed.clone(),
        signature: signer.sign(&to_be_signed).to_vec(),
        to_be_signed,
        signature_algorithm: der(der::OBJECT_IDENTIFIER, crate::keys::OID_ED25519),
        issuer: issuer.to_vec(),
        subject: subject.to_vec(),
        not_before: 0,
        not_after: i64::MAX,
        public_key: PublicKey::Ed25519(signer.public.to_vec()),
        is_certificate_authority,
        path_length_limit: None,
        key_usage: None,
        extended_key_usage: None,
        dns_names: Vec::new(),
        ip_addresses: Vec::new(),
        has_name_constraints: false,
    }
}

#[test]
fn path_building_gives_up_after_a_bounded_number_of_signature_checks() {
    let attacker_key = Ed25519Key::from_seed(&[9; 32]);
    let mut chain = vec![self_signed_style_certificate(&attacker_key, b"leaf", b"loop", 0, false)];
    for serial in 1..=16 {
        chain.push(self_signed_style_certificate(&attacker_key, b"loop", b"loop", serial, true));
    }
    let started = std::time::Instant::now();
    let error = verify_for_server(&chain, &RootStore::new(), UNIX_TIME_2026_12_21).err().unwrap();
    assert!(matches!(error, Error::UnknownIssuer(_)), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
}

#[test]
fn servers_name_an_unknown_plaintext_content_type_as_such() {
    let unknown_content_type = vec![99, 3, 3, 0, 1, 0];
    let error = TlsStream::accept(ScriptedPeer::sending(unknown_content_type), &server_config(CHAIN, LEAF_KEY)).err().unwrap();
    assert!(matches!(&error, Error::Protocol(Alert::UnexpectedMessage, reason) if reason == "unknown content type"), "{error}");
}

#[test]
fn servers_refuse_change_cipher_spec_before_the_client_hello() {
    let change_cipher_spec_first = vec![20, 3, 3, 0, 1, 1];
    let error = TlsStream::accept(ScriptedPeer::sending(change_cipher_spec_first), &server_config(CHAIN, LEAF_KEY)).err().unwrap();
    assert!(matches!(error, Error::Protocol(Alert::UnexpectedMessage, _)), "{error}");
}

#[test]
fn clients_refuse_host_names_and_alpn_protocols_that_cannot_be_encoded() {
    let config = ClientConfig::new(roots(&[ROOT]));
    let long_host = "a".repeat(256);
    assert!(matches!(TlsStream::connect(ScriptedPeer::sending(Vec::new()), &long_host, &config), Err(Error::Config(_))));
    let mut empty_protocol = ClientConfig::new(roots(&[ROOT]));
    empty_protocol.alpn = vec![Vec::new()];
    assert!(matches!(TlsStream::connect(ScriptedPeer::sending(Vec::new()), "localhost", &empty_protocol), Err(Error::Config(_))));
}

#[test]
fn booleans_other_than_der_true_and_false_are_refused() {
    assert_eq!(der::boolean(&[0xff]), Ok(true));
    assert_eq!(der::boolean(&[0x00]), Ok(false));
    assert!(der::boolean(&[0x01]).is_err());
    assert!(der::boolean(&[]).is_err());
    let root = pem::certificates(ROOT).unwrap().remove(0);
    Certificate::parse(&root).unwrap();
    let encoded_true = [der::BOOLEAN, 1, 0xff];
    let positions: Vec<usize> = (0..root.len() - 2).filter(|&position| root[position..position + 3] == encoded_true).collect();
    assert_eq!(positions.len(), 3, "two critical flags and the CA flag");
    for position in positions {
        let mut with_other_true = root.clone();
        with_other_true[position + 2] = 0x01;
        assert!(matches!(Certificate::parse(&with_other_true), Err(Error::BadCertificate(_))), "position {position}");
    }
}

#[test]
fn ip_addresses_in_brackets_are_verified_as_addresses_and_send_no_server_name() {
    assert_eq!(verify::host_ip_address("[::1]"), verify::host_ip_address("::1"));
    assert_eq!(verify::host_ip_address("[::1]").map(|address| address.len()), Some(16));
    assert_eq!(verify::host_ip_address("localhost"), None);
    for host in ["[::1]", "::1", "127.0.0.1", ""] {
        assert!(!crate::client::sends_server_name(host), "{host}");
    }
    assert!(crate::client::sends_server_name("localhost"));
    let mut peer = ScriptedPeer::sending(Vec::new());
    let _ = TlsStream::connect(&mut peer, "[::1]", &ClientConfig::new(roots(&[ROOT])));
    assert!(!peer.written.is_empty());
    assert!(!peer.written.windows(5).any(|window| window == b"[::1]"));
}
