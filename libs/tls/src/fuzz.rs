use crate::codec::handshake_message;
use crate::error::Error;
use crate::handshake::{KEY_UPDATE, NEW_SESSION_TICKET};
use crate::keys::SigningKey;
use crate::pem;
use crate::record::{TlsStream, ALERT, APPLICATION_DATA, HANDSHAKE};
use crate::scripted_server::{
    client_with_application_keys, honest_server_response, leave_unchanged, plaintext_records, roots, sealed_records, server_config, FlightEdits,
    ReactivePeer, ScriptedPeer, CHAIN, LEAF_KEY, RECORD_HEADER_LENGTH, ROOT, UNIX_TIME_2026_12_21,
};
use crate::suite::{Suite, TrafficKeys, TLS_AES_128_GCM_SHA256};
use crate::verify::{self, RootStore};
use crate::x509::{self, Certificate};
use crate::ClientConfig;
use std::io::Read;
use std::time::{Duration, Instant};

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

fn real_client_hello() -> Vec<u8> {
    let mut peer = ScriptedPeer::sending(Vec::new());
    let _ = TlsStream::connect(&mut peer, "localhost", &ClientConfig::new(roots(&[ROOT])));
    let record_length = u16::from_be_bytes([peer.written[3], peer.written[4]]) as usize;
    peer.written.truncate(RECORD_HEADER_LENGTH + record_length);
    peer.written
}

fn connect(respond: impl FnMut(&[u8]) -> Vec<u8>) -> Result<(), Error> {
    let mut config = ClientConfig::new(roots(&[ROOT]));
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

#[test]
fn parsers_survive_mutated_input() {
    let mut campaign = Campaign::from_environment();

    let client_hello = real_client_hello();
    let config = server_config(CHAIN, LEAF_KEY);
    campaign.run("ClientHello records", |mutator| {
        let mut records = client_hello.clone();
        mutator.mutate(&mut records);
        let _ = TlsStream::accept(ScriptedPeer::sending(records), &config);
    });
    campaign.run("ClientHello message", |mutator| {
        let mut message = client_hello[RECORD_HEADER_LENGTH..].to_vec();
        mutator.mutate(&mut message);
        let _ = TlsStream::accept(ScriptedPeer::sending(plaintext_records(HANDSHAKE, &message)), &config);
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
        let mut client = client_with_application_keys(sent, &secret, &secret);
        let mut received = Vec::new();
        let _ = client.read_to_end(&mut received);
    });

    let encodings: Vec<Vec<u8>> = CERTIFICATE_BUNDLES.iter().flat_map(|bundle| pem::certificates(bundle).unwrap()).collect();
    let root_store = roots(&[ROOT]);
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
        let _ = verify::verify_chain(&chain, &root_store, UNIX_TIME_2026_12_21, x509::OID_SERVER_AUTH);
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
