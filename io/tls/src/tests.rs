use crate::client::*;
use crate::error::{Alert, Error};
use crate::keys::SigningKey;
use crate::record::TlsStream;
use crate::server::ServerConfig;
use crate::suite::*;
use crate::verify::{self, dns_matches, RootStore};
use crate::x509::{self, Certificate};
use crypto::util::{hex, unhex};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

const TRACE: &str = include_str!("rfc8448_simple.txt");

/// The `n`th field `field` of a step whose description contains `step`, in RFC 8448's
/// simple 1-RTT trace.
fn trace(step: &str, field: &str, n: usize) -> Vec<u8> {
    let mut seen = 0;
    for line in TRACE.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts[0].contains(step) && parts[1] == field {
            if seen == n {
                return unhex(parts[2]).unwrap_or_default();
            }
            seen += 1;
        }
    }
    panic!("no {step} {field}");
}

/// A peer that has already sent `input`; what we write is kept.
struct Pipe {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Pipe {
    fn new(input: Vec<u8>) -> Pipe {
        Pipe { input: Cursor::new(input), output: Vec::new() }
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn rfc8448_key_schedule() {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let h = suite.hash;
    let client_private: [u8; 32] = trace("client create an ephemeral", "private key", 0).try_into().unwrap();
    let server_public: [u8; 32] = trace("server create an ephemeral", "public key", 0).try_into().unwrap();
    assert_eq!(hex(&crypto::curve25519::x25519_base(&client_private)), hex(&trace("client create an ephemeral", "public key", 0)));
    let shared = crypto::curve25519::x25519(&client_private, &server_public);
    assert_eq!(hex(&shared), hex(&trace("server extract secret \"handshake\"", "IKM", 0)));

    let schedule = Schedule::new(h, &shared);
    assert_eq!(hex(&schedule.handshake_secret), hex(&trace("server extract secret \"handshake\"", "secret", 0)));
    assert_eq!(hex(&schedule.master_secret), hex(&trace("server extract secret \"master\"", "secret", 0)));

    let client_hello = trace("client construct a ClientHello", "ClientHello", 0);
    let server_hello = trace("server construct a ServerHello", "ServerHello", 0);
    let mut transcript = client_hello.clone();
    transcript.extend_from_slice(&server_hello);
    assert_eq!(hex(&h.hash(&transcript)), hex(&trace("c hs traffic", "hash", 0)));
    let (c_hs, s_hs) = schedule.handshake_secrets(&h.hash(&transcript));
    assert_eq!(hex(&c_hs), hex(&trace("c hs traffic", "expanded", 0)));
    assert_eq!(hex(&s_hs), hex(&trace("s hs traffic", "expanded", 0)));

    let server_keys = TrafficKeys::new(suite, s_hs.clone());
    assert_eq!(hex(&server_keys.iv), hex(&trace("server derive write traffic keys for handshake", "iv expanded", 0)));
    let client_keys = TrafficKeys::new(suite, c_hs.clone());
    assert_eq!(hex(&client_keys.iv), hex(&trace("server derive read traffic keys for handshake", "iv expanded", 0)));

    // The server's encrypted flight decrypts to EncryptedExtensions through Finished.
    let record = trace("server send handshake record", "complete record", 1);
    let flight = trace("server send handshake record", "payload", 1);
    let inner = server_keys.aead.open(&server_keys.nonce(), &record[..5], &record[5..]).unwrap();
    assert_eq!(hex(&inner[..inner.len() - 1]), hex(&flight));
    assert_eq!(inner[inner.len() - 1], crate::record::HANDSHAKE);

    // Each message, taken apart by the proved header reader.
    let mut messages = Vec::new();
    let mut rest = &flight[..];
    while !rest.is_empty() {
        let (kind, end) = frame::handshake(rest).unwrap();
        messages.push((kind, rest[..end].to_vec()));
        rest = &rest[end..];
    }
    let kinds: Vec<u8> = messages.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, vec![ENCRYPTED_EXTENSIONS, CERTIFICATE, CERTIFICATE_VERIFY, FINISHED]);
    assert_eq!(hex(&messages[0].1), hex(&trace("EncryptedExtensions", "EncryptedExtensions", 0)));

    // CertificateVerify is the server's RSA-PSS signature over the transcript.
    transcript.extend_from_slice(&messages[0].1);
    transcript.extend_from_slice(&messages[1].1);
    let (_, chain) = parse_certificate(&messages[1].1[4..]).unwrap();
    let (scheme, signature) = parse_certificate_verify(&messages[2].1[4..]).unwrap();
    assert_eq!(scheme, crate::keys::RSA_PSS_RSAE_SHA256);
    // The trace's key has 1024 bits, which certificates aren't allowed, so it's read here.
    let mut d = crate::der::Der::new(&chain[0]);
    let mut cert = d.sequence().unwrap();
    let mut tbs = cert.sequence().unwrap();
    tbs.expect(crate::der::explicit(0)).unwrap();
    for _ in 0..5 {
        tbs.next().unwrap();
    }
    let mut spki = tbs.sequence().unwrap();
    spki.sequence().unwrap();
    let key_bits = crate::der::bit_string_bytes(spki.expect(crate::der::BIT_STRING).unwrap()).unwrap();
    let mut rsa = crate::der::Der::new(key_bits).sequence().unwrap();
    let n = crate::der::unsigned(rsa.expect(crate::der::INTEGER).unwrap()).unwrap();
    let e = crate::der::unsigned(rsa.expect(crate::der::INTEGER).unwrap()).unwrap();
    let key = crypto::rsa::RsaPublicKey::new(n, e).unwrap();
    let content = verify_content(true, &h.hash(&transcript));
    assert!(key.verify_pss(crypto::ec::Hash::Sha256, &content, &signature, 32));
    assert!(!key.verify_pss(crypto::ec::Hash::Sha256, &verify_content(false, &h.hash(&transcript)), &signature, 32));
    transcript.extend_from_slice(&messages[2].1);

    let server_finished = schedule.finished(&s_hs, &h.hash(&transcript));
    assert_eq!(hex(&server_finished), hex(&trace("server calculate finished", "finished", 0)));
    assert_eq!(hex(&messages[3].1[4..]), hex(&server_finished));
    transcript.extend_from_slice(&messages[3].1);
    assert_eq!(hex(&h.hash(&transcript)), hex(&trace("c ap traffic", "hash", 0)));
    let (c_ap, s_ap) = schedule.application_secrets(&h.hash(&transcript));
    assert_eq!(hex(&c_ap), hex(&trace("c ap traffic", "expanded", 0)));
    assert_eq!(hex(&s_ap), hex(&trace("s ap traffic", "expanded", 0)));

    // The client's Finished, sealed exactly as in the trace.
    let client_finished = schedule.finished(&c_hs, &h.hash(&transcript));
    assert_eq!(hex(&client_finished), hex(&trace("client calculate finished", "finished", 0)));
    let mut pipe = TlsStream::new(Pipe::new(Vec::new()), true);
    pipe.ccs_pending = false;
    pipe.write_keys = Some(client_keys);
    pipe.send_handshake(&crate::codec::handshake_message(FINISHED, &client_finished)).unwrap();
    assert_eq!(hex(&pipe.get_ref().output), hex(&trace("client send handshake record", "complete record", 1)));
}

#[test]
fn rfc8448_application_records() {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let s_ap = trace("s ap traffic", "expanded", 0);
    let c_ap = trace("c ap traffic", "expanded", 0);
    // The server sends a NewSessionTicket, data, and close_notify; the client reads them.
    let mut input = trace("server send handshake record", "complete record", 2);
    input.extend(trace("server send application_data record", "complete record", 0));
    input.extend(trace("server send alert record", "complete record", 0));
    let mut client = TlsStream::new(Pipe::new(input), true);
    client.ccs_pending = false;
    client.read_keys = Some(TrafficKeys::new(suite, s_ap));
    client.write_keys = Some(TrafficKeys::new(suite, c_ap));
    client.handshaking = false;
    let mut data = Vec::new();
    client.read_to_end(&mut data).unwrap();
    assert_eq!(hex(&data), hex(&trace("server send application_data record", "payload", 0)));
    // And sends the same data, and its close_notify, as the trace has them.
    client.write_all(&trace("client send application_data record", "payload", 0)).unwrap();
    client.close().unwrap();
    let mut expected = trace("client send application_data record", "complete record", 0);
    expected.extend(trace("client send alert record", "complete record", 0));
    assert_eq!(hex(&client.get_ref().output), hex(&expected));
}

#[test]
fn records_are_checked() {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let s_ap = trace("s ap traffic", "expanded", 0);
    let keyed = |input: Vec<u8>| {
        let mut t = TlsStream::new(Pipe::new(input), true);
        t.read_keys = Some(TrafficKeys::new(suite, s_ap.clone()));
        t.handshaking = false;
        t
    };
    // Truncated: the record stops early.
    let mut record = trace("server send handshake record", "complete record", 2);
    record.truncate(record.len() - 3);
    let mut t = keyed(record);
    let mut buf = [0u8; 100];
    assert!(t.read(&mut buf).is_err());
    assert!(matches!(t.failed, Some(Error::Protocol(Alert::DecodeError, _))));
    // Oversized: a header announcing more than 2^14 + 256 bytes.
    let mut t = keyed(vec![23, 3, 3, 0x41, 0x01, 0]);
    assert!(t.read(&mut buf).is_err());
    assert!(matches!(t.failed, Some(Error::Protocol(Alert::RecordOverflow, _))));
    // A flipped bit fails authentication.
    let mut record = trace("server send handshake record", "complete record", 2);
    record[20] ^= 1;
    let mut t = keyed(record);
    assert!(t.read(&mut buf).is_err());
    assert!(matches!(t.failed, Some(Error::Protocol(Alert::BadRecordMac, _))));
    // We told the peer, with an alert record.
    assert!(!t.get_ref().output.is_empty());
    // A plaintext record once keys are set.
    let mut t = keyed(vec![22, 3, 3, 0, 4, 1, 0, 0, 0]);
    assert!(t.read(&mut buf).is_err());
    assert!(matches!(t.failed, Some(Error::Protocol(Alert::UnexpectedMessage, _))));
}

fn roots(files: &[&str]) -> Arc<RootStore> {
    let mut store = RootStore::new();
    for f in files {
        store.add_pem(f).unwrap();
    }
    Arc::new(store)
}

const ROOT: &str = include_str!("testdata/root.pem");
const CHAIN: &str = include_str!("testdata/chain.pem");
const LEAF_KEY: &str = include_str!("testdata/leaf.key.pem");

fn chain_of(pem: &str) -> Vec<Certificate> {
    crate::pem::certificates(pem).unwrap().iter().map(|d| Certificate::parse(d).unwrap()).collect()
}

/// 2026-12-21, within every test certificate's validity but the expired one's.
const NOW: i64 = 1798243200;

#[test]
fn chains_are_verified() {
    let store = roots(&[ROOT]);
    let chain = chain_of(CHAIN);
    let path = verify::verify_chain(&chain, &store, NOW, x509::OID_SERVER_AUTH).unwrap();
    assert_eq!(path.len(), 3);
    verify::verify_name(&chain[0], "localhost").unwrap();
    verify::verify_name(&chain[0], "a.test.example").unwrap();
    verify::verify_name(&chain[0], "127.0.0.1").unwrap();
    assert!(matches!(verify::verify_name(&chain[0], "b.a.test.example"), Err(Error::WrongName(_))));
    assert!(matches!(verify::verify_name(&chain[0], "127.0.0.2"), Err(Error::WrongName(_))));
    assert!(matches!(verify::verify_name(&chain[0], "example.com"), Err(Error::WrongName(_))));
    // The intermediate missing: no path.
    assert!(verify::verify_chain(&chain[..1], &store, NOW, x509::OID_SERVER_AUTH).is_err());
    // Expired.
    let expired = chain_of(include_str!("testdata/expired_chain.pem"));
    assert!(matches!(verify::verify_chain(&expired, &store, NOW, x509::OID_SERVER_AUTH), Err(Error::Expired(_))));
    // Before its time.
    assert!(matches!(verify::verify_chain(&chain, &store, 1600000000, x509::OID_SERVER_AUTH), Err(Error::Expired(_))));
    // Under an untrusted root that claims the intermediate's name.
    let evil = chain_of(include_str!("testdata/untrusted_chain.pem"));
    assert!(verify::verify_chain(&evil, &store, NOW, x509::OID_SERVER_AUTH).is_err());
    // A bad signature: one bit of the leaf's signature flipped.
    let mut bad = chain.clone();
    let last = bad[0].signature.len() - 5;
    bad[0].signature[last] ^= 1;
    assert!(verify::verify_chain(&bad, &store, NOW, x509::OID_SERVER_AUTH).is_err());
    // A client certificate isn't for servers.
    let client = chain_of(include_str!("testdata/client.pem"));
    assert!(verify::verify_chain(&client, &store, NOW, x509::OID_SERVER_AUTH).is_err());
    verify::verify_chain(&client, &store, NOW, x509::OID_CLIENT_AUTH).unwrap();
    // Ed25519, RSA PKCS #1, RSA-PSS and P-384 with SHA-384.
    let ed = chain_of(include_str!("testdata/ed_chain.pem"));
    verify::verify_chain(&ed, &store, NOW, x509::OID_SERVER_AUTH).unwrap();
    let rsa_roots = roots(&[include_str!("testdata/rsa_root.pem"), include_str!("testdata/p384_root.pem")]);
    for f in [include_str!("testdata/rsa_leaf.pem"), include_str!("testdata/rsa_pss_leaf.pem"), include_str!("testdata/p384_leaf.pem")] {
        verify::verify_chain(&chain_of(f), &rsa_roots, NOW, x509::OID_SERVER_AUTH).unwrap();
    }
}

#[test]
fn names_match() {
    assert!(dns_matches("*.example.com", "a.example.com"));
    assert!(!dns_matches("*.example.com", "example.com"));
    assert!(!dns_matches("*.example.com", "a.b.example.com"));
    assert!(!dns_matches("*.com", "example.com"));
    assert!(!dns_matches("a*.example.com", "ab.example.com"));
    assert!(dns_matches("example.com", "example.com."));
    assert!(dns_matches("Example.COM", "example.com"));
    assert!(!dns_matches("", "example.com"));
}

#[test]
fn times_parse() {
    assert_eq!(x509::parse_time(crate::der::UTC_TIME, b"700101000000Z").unwrap(), 0);
    assert_eq!(x509::parse_time(crate::der::GENERALIZED_TIME, b"20380119031408Z").unwrap(), 2147483648);
    assert_eq!(x509::parse_time(crate::der::UTC_TIME, b"491231235959Z").unwrap(), 2524607999);
    assert!(x509::parse_time(crate::der::UTC_TIME, b"491231235959").is_err());
}

#[test]
fn keys_load() {
    let k = SigningKey::from_pem(LEAF_KEY).unwrap();
    let k2 = SigningKey::from_pem(include_str!("testdata/leaf.sec1.pem")).unwrap();
    assert_eq!(k.public_bytes(), k2.public_bytes());
    let leaf = &chain_of(CHAIN)[0];
    let sig = k.sign(b"hello");
    assert!(leaf.public_key.verify_scheme(k.scheme(), b"hello", &sig));
    let ed = SigningKey::from_pem(include_str!("testdata/ed.key.pem")).unwrap();
    let ed_leaf = &chain_of(include_str!("testdata/ed_chain.pem"))[0];
    assert!(ed_leaf.public_key.verify_scheme(ed.scheme(), b"hi", &ed.sign(b"hi")));
    assert_eq!(crate::pem::base64_decode(&crate::pem::base64_encode(b"abcde")).unwrap(), b"abcde".to_vec());
}

/// A TLS 1.2 ServerHello, with the downgrade sentinel or not.
fn tls12_server_hello(sentinel: bool) -> Vec<u8> {
    let mut random = [7u8; 32];
    if sentinel {
        random[24..].copy_from_slice(&DOWNGRADE_TLS12);
    }
    let mut w = crate::codec::Writer::new();
    w.u16(0x0303).bytes(&random).vector(1, &[]).u16(0xc02f).u8(0).open(2).close();
    let message = crate::codec::handshake_message(SERVER_HELLO, &w.finish());
    let mut record = vec![22, 3, 3];
    record.extend_from_slice(&(message.len() as u16).to_be_bytes());
    record.extend(message);
    record
}

#[test]
fn downgrades_are_refused() {
    let config = ClientConfig::new(roots(&[ROOT]));
    let e = TlsStream::connect(Pipe::new(tls12_server_hello(true)), "localhost", &config).err().unwrap();
    assert!(matches!(e, Error::Protocol(Alert::IllegalParameter, _)), "{e}");
    let e = TlsStream::connect(Pipe::new(tls12_server_hello(false)), "localhost", &config).err().unwrap();
    assert!(matches!(e, Error::Protocol(Alert::ProtocolVersion, _)), "{e}");
}

#[test]
fn servers_refuse_old_clients() {
    let cert = CertifiedKey { chain: crate::pem::certificates(CHAIN).unwrap(), key: SigningKey::from_pem(LEAF_KEY).unwrap() };
    // A TLS 1.2 ClientHello: no supported_versions.
    let mut w = crate::codec::Writer::new();
    w.u16(0x0303).bytes(&[1u8; 32]).vector(1, &[]).open(2).u16(0xc02f).close().vector(1, &[0]);
    let message = crate::codec::handshake_message(CLIENT_HELLO, &w.finish());
    let mut record = vec![22, 3, 1];
    record.extend_from_slice(&(message.len() as u16).to_be_bytes());
    record.extend(message);
    let e = TlsStream::accept(Pipe::new(record), &ServerConfig::new(cert)).err().unwrap();
    assert!(matches!(e, Error::Protocol(Alert::ProtocolVersion, _)), "{e}");
}

/// A client and a server on loopback, over TCP.
fn pair(server: ServerConfig, client: ClientConfig, host: &str) -> (Result<TlsStream<std::net::TcpStream>, Error>, Result<TlsStream<std::net::TcpStream>, Error>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let tls = TlsStream::accept(socket, &server);
        match tls {
            Ok(mut tls) => {
                let mut buf = [0u8; 5];
                if tls.read_exact(&mut buf).is_ok() {
                    let _ = tls.write_all(&buf);
                    let _ = tls.write_all(b" back");
                }
                let _ = tls.close();
                Ok(tls)
            }
            Err(e) => Err(e),
        }
    });
    let socket = std::net::TcpStream::connect(address).unwrap();
    socket.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let mut c = TlsStream::connect(socket, host, &client);
    if let Ok(tls) = c.as_mut() {
        tls.write_all(b"hello").unwrap();
        let mut got = Vec::new();
        tls.read_to_end(&mut got).unwrap();
        assert_eq!(got, b"hello back".to_vec());
    } else {
        // Unblock the server.
    }
    let s = handle.join().unwrap();
    (c, s)
}

fn server_config(chain: &str, key: &str) -> ServerConfig {
    ServerConfig::new(CertifiedKey { chain: crate::pem::certificates(chain).unwrap(), key: SigningKey::from_pem(key).unwrap() })
}

#[test]
fn handshakes_in_process() {
    for suite in [TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384, TLS_CHACHA20_POLY1305_SHA256] {
        for groups in [vec![X25519], vec![SECP256R1]] {
            let mut client = ClientConfig::new(roots(&[ROOT]));
            client.suites = vec![suite];
            client.key_share_groups = groups.clone();
            client.alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            let mut server = server_config(CHAIN, LEAF_KEY);
            server.alpn = vec![b"http/1.1".to_vec()];
            let (c, s) = pair(server, client, "localhost");
            let c = c.unwrap();
            let s = s.unwrap();
            assert_eq!(c.cipher_suite(), Suite::from_id(suite).map(|s| s.name()));
            assert_eq!(c.group(), groups[0]);
            assert_eq!(c.alpn(), Some(&b"http/1.1"[..]));
            assert_eq!(s.server_name(), Some("localhost"));
        }
    }
    // Ed25519.
    let (c, _) = pair(server_config(include_str!("testdata/ed_chain.pem"), include_str!("testdata/ed.key.pem")), ClientConfig::new(roots(&[ROOT])), "localhost");
    c.unwrap();
}

#[test]
fn hello_retry_in_process() {
    // A client that sends no key share at first: the server asks again for x25519.
    let mut client = ClientConfig::new(roots(&[ROOT]));
    client.key_share_groups = vec![];
    let (c, _) = pair(server_config(CHAIN, LEAF_KEY), client, "localhost");
    let c = c.unwrap();
    assert_eq!(c.group(), X25519);
}

#[test]
fn bad_peers_in_process() {
    let client = || ClientConfig::new(roots(&[ROOT]));
    let (c, s) = pair(server_config(include_str!("testdata/expired_chain.pem"), LEAF_KEY), client(), "localhost");
    assert!(matches!(c.err().unwrap(), Error::Expired(_)));
    assert!(matches!(s.err().unwrap(), Error::PeerAlert(Alert::CertificateExpired)));
    let (c, _) = pair(server_config(CHAIN, LEAF_KEY), client(), "other.example");
    assert!(matches!(c.err().unwrap(), Error::WrongName(_)));
    let (c, _) = pair(server_config(CHAIN, LEAF_KEY), ClientConfig::new(roots(&[include_str!("testdata/rsa_root.pem")])), "localhost");
    assert!(matches!(c.err().unwrap(), Error::UnknownIssuer(_)));
    // A server whose key isn't its certificate's: CertificateVerify fails.
    let (c, _) = pair(server_config(CHAIN, include_str!("testdata/client.key.pem")), client(), "localhost");
    assert!(matches!(c.err().unwrap(), Error::Protocol(Alert::DecryptError, _)));
    // ALPN with nothing in common.
    let mut cc = client();
    cc.alpn = vec![b"h2".to_vec()];
    let mut sc = server_config(CHAIN, LEAF_KEY);
    sc.alpn = vec![b"http/1.1".to_vec()];
    let (c, _) = pair(sc, cc, "localhost");
    assert!(matches!(c.err().unwrap(), Error::PeerAlert(Alert::NoApplicationProtocol)));
}

#[test]
fn key_updates_in_process() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = server_config(CHAIN, LEAF_KEY);
    let handle = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut tls = TlsStream::accept(socket, &server).unwrap();
        let mut buf = [0u8; 3];
        for _ in 0..3 {
            tls.read_exact(&mut buf).unwrap();
            tls.write_all(&buf).unwrap();
        }
    });
    let socket = std::net::TcpStream::connect(address).unwrap();
    let mut tls = TlsStream::connect(socket, "localhost", &ClientConfig::new(roots(&[ROOT]))).unwrap();
    let mut buf = [0u8; 3];
    for round in 0..3u8 {
        // Ask the server to update too, so both directions move on.
        tls.update_write_keys(true).unwrap();
        tls.write_all(&[round; 3]).unwrap();
        tls.read_exact(&mut buf).unwrap();
        assert_eq!(buf, [round; 3]);
    }
    handle.join().unwrap();
}

#[test]
fn split_halves_in_process() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = server_config(CHAIN, LEAF_KEY);
    let handle = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let tls = TlsStream::accept(socket, &server).unwrap();
        let (mut reader, mut writer) = tls.split().unwrap();
        // One thread reads lines while this one writes them back, as HTTP/2 would.
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let reading = std::thread::spawn(move || {
            let mut buf = [0u8; 4];
            while reader.read_exact(&mut buf).is_ok() {
                if tx.send(buf.to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut sent = 0;
        while let Ok(msg) = rx.recv() {
            writer.write_all(&msg).unwrap();
            sent += 1;
            if sent == 2 {
                writer.update_keys(false).unwrap();
            }
            if sent == 4 {
                break;
            }
        }
        writer.close();
        reading.join().unwrap();
    });
    let socket = std::net::TcpStream::connect(address).unwrap();
    socket.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let mut tls = TlsStream::connect(socket, "localhost", &ClientConfig::new(roots(&[ROOT]))).unwrap();
    let mut buf = [0u8; 4];
    for i in 0..4u8 {
        if i == 1 {
            // The server's reader half answers this through its writer half.
            tls.update_write_keys(true).unwrap();
        }
        tls.write_all(&[i; 4]).unwrap();
        tls.read_exact(&mut buf).unwrap();
        assert_eq!(buf, [i; 4]);
    }
    let mut rest = Vec::new();
    tls.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
    let _ = tls.close();
    handle.join().unwrap();
}
