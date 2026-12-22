use crate::codec::handshake_message;
use crate::error::Error;
use crate::handshake::{KEY_UPDATE, NEW_SESSION_TICKET};
use crate::keys::SigningKey;
use crate::pem;
use crate::record::{TlsStream, ALERT, APPLICATION_DATA, HANDSHAKE};
use crate::scripted_server::{honest_server_response, plaintext_records, sealed_records, FlightEdits, ReactivePeer, CHAIN, LEAF_KEY};
use crate::server::ServerConfig;
use crate::suite::{Suite, TrafficKeys, TLS_AES_128_GCM_SHA256};
use crate::verify::{self, RootStore};
use crate::x509::{self, Certificate};
use crate::{CertifiedKey, ClientConfig};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ROOT: &str = include_str!("testdata/root.pem");
const CERTIFICATE_BUNDLES: [&str; 12] = [
    include_str!("testdata/root.pem"),
    include_str!("testdata/chain.pem"),
    include_str!("testdata/inter.pem"),
    include_str!("testdata/ed_chain.pem"),
    include_str!("testdata/expired_chain.pem"),
    include_str!("testdata/other_chain.pem"),
    include_str!("testdata/p384_leaf.pem"),
    include_str!("testdata/p384_root.pem"),
    include_str!("testdata/rsa_leaf.pem"),
    include_str!("testdata/rsa_pss_leaf.pem"),
    include_str!("testdata/rsa_root.pem"),
    include_str!("testdata/untrusted_chain.pem"),
];
const KEYS: [&str; 4] = [
    include_str!("testdata/leaf.key.pem"),
    include_str!("testdata/leaf.sec1.pem"),
    include_str!("testdata/ed.key.pem"),
    include_str!("testdata/client.key.pem"),
];
const DEFAULT_CASES_PER_TARGET: u64 = 60;
const SLOWEST_ACCEPTABLE_CASE: Duration = Duration::from_secs(5);
const INTERESTING_BYTES: [u8; 8] = [0x00, 0x01, 0x7f, 0x80, 0x81, 0xfe, 0xff, 0x20];
const UNIX_TIME_2026_12_21: i64 = 1798243200;
const RECORD_HEADER_LENGTH: usize = 5;

struct Mutator {
    state: u64,
}

impl Mutator {
    fn new(seed: u64) -> Mutator {
        Mutator { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d049bb133111eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next() % bound as u64) as usize
        }
    }

    fn mutate(&mut self, input: &mut Vec<u8>) {
        for _ in 0..1 + self.below(4) {
            let position = self.below(input.len());
            match self.below(7) {
                0 if !input.is_empty() => input[position] ^= 1 << self.below(8),
                1 if !input.is_empty() => input[position] = INTERESTING_BYTES[self.below(INTERESTING_BYTES.len())],
                2 if !input.is_empty() => input[position] = input[position].wrapping_add(if self.below(2) == 0 { 1 } else { 255 }),
                3 => {
                    let inserted: Vec<u8> = (0..1 + self.below(16)).map(|_| self.next() as u8).collect();
                    insert_at(input, position, &inserted);
                }
                4 if !input.is_empty() => {
                    let end = (position + 1 + self.below(16)).min(input.len());
                    input.drain(position..end);
                }
                5 if !input.is_empty() => {
                    let end = (position + 1 + self.below(32)).min(input.len());
                    let copied = input[position..end].to_vec();
                    let destination = self.below(input.len());
                    insert_at(input, destination, &copied);
                }
                _ => input.truncate(position),
            }
        }
    }
}

fn insert_at(input: &mut Vec<u8>, position: usize, inserted: &[u8]) {
    let tail = input.split_off(position);
    input.extend_from_slice(inserted);
    input.extend(tail);
}

fn leave_unchanged(_: &mut Vec<Vec<u8>>) {}

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

struct Campaign {
    mutator: Mutator,
    cases_per_target: u64,
    time_per_target: Option<Duration>,
    is_tracing: bool,
    slowest: Duration,
    cases_run: u64,
}

impl Campaign {
    fn from_environment() -> Campaign {
        let seconds_per_target = setting("QEDACT_FUZZ_SECONDS_PER_TARGET", 0);
        Campaign {
            mutator: Mutator::new(setting("QEDACT_FUZZ_SEED", 1)),
            cases_per_target: setting("QEDACT_FUZZ_CASES", DEFAULT_CASES_PER_TARGET),
            time_per_target: (seconds_per_target > 0).then(|| Duration::from_secs(seconds_per_target)),
            is_tracing: std::env::var("QEDACT_FUZZ_TRACE").is_ok(),
            slowest: Duration::ZERO,
            cases_run: 0,
        }
    }

    fn run(&mut self, target: &str, mut case: impl FnMut(&mut Mutator)) {
        let mut case_number = 0u64;
        let deadline = self.time_per_target.map(|duration| Instant::now() + duration);
        loop {
            let is_done = match deadline {
                Some(deadline) => Instant::now() >= deadline,
                None => case_number >= self.cases_per_target,
            };
            if is_done {
                break;
            }
            if self.is_tracing {
                eprintln!("fuzz {target} case {case_number} state {:#x}", self.mutator.state);
            }
            let started = Instant::now();
            case(&mut self.mutator);
            let elapsed = started.elapsed();
            assert!(elapsed < SLOWEST_ACCEPTABLE_CASE, "{target} case {case_number} took {elapsed:?}");
            self.slowest = self.slowest.max(elapsed);
            case_number += 1;
            self.cases_run += 1;
        }
        eprintln!("fuzz {target}: {case_number} cases");
    }
}

struct Recorder {
    sent_by_peer: Cursor<Vec<u8>>,
    written: Vec<u8>,
}

impl Read for Recorder {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.sent_by_peer.read(buffer)
    }
}

impl Write for Recorder {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn root_store() -> Arc<RootStore> {
    let mut store = RootStore::new();
    store.add_pem(ROOT).unwrap();
    Arc::new(store)
}

fn real_client_hello() -> Vec<u8> {
    let mut recorder = Recorder { sent_by_peer: Cursor::new(Vec::new()), written: Vec::new() };
    let _ = TlsStream::connect(&mut recorder, "localhost", &ClientConfig::new(root_store()));
    let record_length = u16::from_be_bytes([recorder.written[3], recorder.written[4]]) as usize;
    recorder.written.truncate(RECORD_HEADER_LENGTH + record_length);
    recorder.written
}

fn server_config() -> ServerConfig {
    ServerConfig::new(CertifiedKey { chain: pem::certificates(CHAIN).unwrap(), key: SigningKey::from_pem(LEAF_KEY).unwrap() })
}

fn connect(respond: impl FnMut(&[u8]) -> Vec<u8>) -> Result<(), Error> {
    let mut config = ClientConfig::new(root_store());
    config.alpn = vec![b"h2".to_vec()];
    TlsStream::connect(ReactivePeer::new(respond), "localhost", &config).map(|_| ())
}

fn mutate_one_message(mutator: &mut Mutator, messages: &mut Vec<Vec<u8>>) {
    let chosen = mutator.below(messages.len());
    mutator.mutate(&mut messages[chosen]);
}

fn post_handshake_seeds() -> Vec<(u8, Vec<u8>)> {
    vec![
        (HANDSHAKE, handshake_message(KEY_UPDATE, &[1])),
        (HANDSHAKE, handshake_message(KEY_UPDATE, &[0])),
        (HANDSHAKE, handshake_message(NEW_SESSION_TICKET, &[0, 0, 0, 60, 1, 2, 3, 4, 0, 0, 4, 5, 6, 7, 8, 0, 0])),
        (APPLICATION_DATA, b"application data".to_vec()),
        (ALERT, vec![1, 0]),
        (ALERT, vec![2, 40]),
    ]
}

fn client_with_application_keys(sent_by_server: Vec<u8>, secret: &[u8]) -> TlsStream<Recorder> {
    let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
    let mut client = TlsStream::new(Recorder { sent_by_peer: Cursor::new(sent_by_server), written: Vec::new() }, crate::handshake::Role::Client);
    client.is_change_cipher_spec_pending = false;
    client.read_keys = Some(TrafficKeys::new(suite, secret.to_vec()));
    client.write_keys = Some(TrafficKeys::new(suite, secret.to_vec()));
    client.is_handshaking = false;
    client
}

#[test]
fn parsers_survive_mutated_input() {
    let mut campaign = Campaign::from_environment();

    let client_hello = real_client_hello();
    let config = server_config();
    campaign.run("ClientHello records", |mutator| {
        let mut records = client_hello.clone();
        mutator.mutate(&mut records);
        let _ = TlsStream::accept(Recorder { sent_by_peer: Cursor::new(records), written: Vec::new() }, &config);
    });
    campaign.run("ClientHello message", |mutator| {
        let mut message = client_hello[RECORD_HEADER_LENGTH..].to_vec();
        mutator.mutate(&mut message);
        let _ = TlsStream::accept(Recorder { sent_by_peer: Cursor::new(plaintext_records(HANDSHAKE, &message)), written: Vec::new() }, &config);
    });

    campaign.run("ServerHello and records", |mutator| {
        let _ = connect(|from_client| {
            let mut response = honest_server_response(from_client, FlightEdits { before_signing: &mut leave_unchanged, after_signing: &mut leave_unchanged });
            mutator.mutate(&mut response);
            response
        });
    });
    campaign.run("EncryptedExtensions and Certificate", |mutator| {
        let _ = connect(|from_client| {
            let mut before_signing = |messages: &mut Vec<Vec<u8>>| mutate_one_message(mutator, messages);
            honest_server_response(from_client, FlightEdits { before_signing: &mut before_signing, after_signing: &mut leave_unchanged })
        });
    });
    campaign.run("whole encrypted flight", |mutator| {
        let _ = connect(|from_client| {
            let mut after_signing = |messages: &mut Vec<Vec<u8>>| mutate_one_message(mutator, messages);
            honest_server_response(from_client, FlightEdits { before_signing: &mut leave_unchanged, after_signing: &mut after_signing })
        });
    });

    let seeds = post_handshake_seeds();
    let secret = [0x5au8; 32];
    campaign.run("post-handshake records", |mutator| {
        let suite = Suite::from_id(TLS_AES_128_GCM_SHA256).unwrap();
        let mut server_keys = TrafficKeys::new(suite, secret.to_vec());
        let mut sent = Vec::new();
        for _ in 0..1 + mutator.below(3) {
            let (content_type, mut payload) = seeds[mutator.below(seeds.len())].clone();
            mutator.mutate(&mut payload);
            let content_type = if mutator.below(8) == 0 { mutator.next() as u8 } else { content_type };
            sent.extend(sealed_records(&mut server_keys, content_type, &payload));
        }
        let mut client = client_with_application_keys(sent, &secret);
        let mut received = Vec::new();
        let _ = client.read_to_end(&mut received);
    });

    let encodings: Vec<Vec<u8>> = CERTIFICATE_BUNDLES.iter().flat_map(|bundle| pem::certificates(bundle).unwrap()).collect();
    let roots = root_store();
    campaign.run("X.509 certificates and chains", |mutator| {
        let mut chain: Vec<Certificate> = Vec::new();
        for encoding in pem::certificates(CHAIN).unwrap() {
            let mut encoding = encoding;
            if mutator.below(2) == 0 {
                mutator.mutate(&mut encoding);
            }
            if let Ok(certificate) = Certificate::parse(&encoding) {
                chain.push(certificate);
            }
        }
        let _ = verify::verify_chain(&chain, &roots, UNIX_TIME_2026_12_21, x509::OID_SERVER_AUTH);
        if let Some(leaf) = chain.first() {
            let _ = verify::verify_name(leaf, "localhost");
            let _ = leaf.common_name();
        }
        let mut encoding = encodings[mutator.below(encodings.len())].clone();
        mutator.mutate(&mut encoding);
        if let Ok(certificate) = Certificate::parse(&encoding) {
            let _ = certificate.common_name();
        }
    });
    campaign.run("PEM keys and bundles", |mutator| {
        let mut text = KEYS[mutator.below(KEYS.len())].as_bytes().to_vec();
        mutator.mutate(&mut text);
        let text = String::from_utf8_lossy(&text).to_string();
        let _ = SigningKey::from_pem(&text);
        let mut bundle = CERTIFICATE_BUNDLES[mutator.below(CERTIFICATE_BUNDLES.len())].as_bytes().to_vec();
        mutator.mutate(&mut bundle);
        let _ = RootStore::new().add_pem(&String::from_utf8_lossy(&bundle));
    });

    eprintln!("fuzzed {} cases; the slowest took {:?}", campaign.cases_run, campaign.slowest);
}
