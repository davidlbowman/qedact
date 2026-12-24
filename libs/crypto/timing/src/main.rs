use crypto::aes::AesGcm;
use crypto::chacha;
use crypto::constant_time;
use crypto::curve25519::{x25519, Ed25519Key};
use crypto::ec::{Curve, P256Key};
use crypto::sha2::Hash;
use std::hint::black_box;
use std::time::Instant;

const USAGE: &str = "usage: timing [--scale FACTOR] [--only NAME]

Runs a dudect-style test on each secret-dependent primitive: it times the operation on one fixed
secret and on random secrets, interleaved at random, each class drawn from its own pool of
separately built inputs so that memory placement is alike, and reports Welch's t between the two
classes, on all measurements and on those under several percentiles. |t| under 4.5 means no
leak was detected; over 10 means the two classes are told apart by time.";

const CROP_PERCENTILES: [f64; 6] = [1.0, 0.99, 0.95, 0.9, 0.75, 0.5];
const SUSPICIOUS_STATISTIC: f64 = 4.5;
const LEAKING_STATISTIC: f64 = 10.0;
const POOL_SIZE: usize = 256;
const WARMUP_FRACTION: usize = 100;
const MESSAGE: &[u8; 64] = b"a record's worth of plaintext, as a TLS record would carry it...";

struct Welch {
    count: [f64; 2],
    mean: [f64; 2],
    squared_deviations: [f64; 2],
}

impl Welch {
    fn new() -> Welch {
        Welch { count: [0.0; 2], mean: [0.0; 2], squared_deviations: [0.0; 2] }
    }

    fn add(&mut self, class: usize, value: f64) {
        self.count[class] += 1.0;
        let delta = value - self.mean[class];
        self.mean[class] += delta / self.count[class];
        self.squared_deviations[class] += delta * (value - self.mean[class]);
    }

    fn statistic(&self) -> f64 {
        if self.count[0] < 2.0 || self.count[1] < 2.0 {
            return 0.0;
        }
        let variance = |class: usize| self.squared_deviations[class] / (self.count[class] - 1.0);
        let standard_error = (variance(0) / self.count[0] + variance(1) / self.count[1]).sqrt();
        if standard_error == 0.0 {
            return 0.0;
        }
        (self.mean[0] - self.mean[1]) / standard_error
    }
}

struct Measurement {
    class: usize,
    nanoseconds: f64,
}

fn random_bytes<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0u8; LENGTH];
    crypto::random::fill(&mut bytes);
    bytes
}

fn measure<Input>(samples: usize, fixed_input: impl Fn() -> Input, random_input: impl Fn() -> Input, operation: impl Fn(&Input)) -> Vec<Measurement> {
    let fixed_pool: Vec<Input> = (0..POOL_SIZE).map(|_| fixed_input()).collect();
    let random_pool: Vec<Input> = (0..POOL_SIZE).map(|_| random_input()).collect();
    let mut classes = vec![0u8; samples];
    crypto::random::fill(&mut classes);
    let mut measurements = Vec::with_capacity(samples);
    for (index, class_byte) in classes.iter().enumerate() {
        let class = (*class_byte & 1) as usize;
        let pool = if class == 0 { &fixed_pool } else { &random_pool };
        let input = &pool[index % POOL_SIZE];
        let started = Instant::now();
        operation(black_box(input));
        let nanoseconds = started.elapsed().as_nanos() as f64;
        measurements.push(Measurement { class, nanoseconds });
    }
    measurements.drain(..samples / WARMUP_FRACTION);
    measurements
}

fn sorted_nanoseconds(measurements: &[Measurement]) -> Vec<f64> {
    let mut sorted: Vec<f64> = measurements.iter().map(|measurement| measurement.nanoseconds).collect();
    sorted.sort_by(|left, right| left.partial_cmp(right).expect("times are numbers"));
    sorted
}

fn largest_statistic(measurements: &[Measurement]) -> (f64, f64) {
    let sorted = sorted_nanoseconds(measurements);
    let mut largest = (0.0f64, 1.0f64);
    for percentile in CROP_PERCENTILES {
        let index = ((sorted.len() as f64 * percentile) as usize).min(sorted.len() - 1);
        let ceiling = sorted[index];
        let mut welch = Welch::new();
        for measurement in measurements.iter().filter(|measurement| measurement.nanoseconds <= ceiling) {
            welch.add(measurement.class, measurement.nanoseconds);
        }
        let statistic = welch.statistic();
        if statistic.abs() > largest.0.abs() {
            largest = (statistic, percentile);
        }
    }
    largest
}

fn median(measurements: &[Measurement]) -> f64 {
    let sorted = sorted_nanoseconds(measurements);
    sorted[sorted.len() / 2]
}

fn verdict(statistic: f64) -> &'static str {
    if statistic.abs() >= LEAKING_STATISTIC {
        "LEAK"
    } else if statistic.abs() >= SUSPICIOUS_STATISTIC {
        "suspicious"
    } else {
        "no leak detected"
    }
}

fn report(name: &str, measurements: Vec<Measurement>) {
    let (statistic, percentile) = largest_statistic(&measurements);
    println!("{name:<44} {:>8} {:>10.0} {:>8.2} {:>6.0}%  {}", measurements.len(), median(&measurements), statistic, percentile * 100.0, verdict(statistic));
}

fn with_tag_differing_at(sealed: &[u8], tag_byte: usize) -> Vec<u8> {
    let mut forged = sealed.to_vec();
    let tag_start = forged.len() - chacha::TAG_SIZE;
    forged[tag_start + tag_byte] ^= 1;
    forged
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--help") {
        println!("{USAGE}");
        return;
    }
    let scale: f64 = arguments.windows(2).find(|pair| pair[0] == "--scale").and_then(|pair| pair[1].parse().ok()).unwrap_or(1.0);
    let only = arguments.windows(2).find(|pair| pair[0] == "--only").map(|pair| pair[1].clone());
    let samples = |base: usize| ((base as f64 * scale) as usize).max(1000);
    let wanted = |name: &str| only.as_ref().map_or(true, |filter| name.contains(filter.as_str()));
    let nonce = [7u8; 12];

    println!("{:<44} {:>8} {:>10} {:>8} {:>7}  verdict", "primitive (fixed vs random secret)", "samples", "median ns", "max t", "crop");

    if wanted("constant_time::equal") {
        let expected = random_bytes::<32>();
        let differing_at = |position: usize| {
            let mut bytes = expected;
            bytes[position] ^= 1;
            bytes
        };
        report(
            "constant_time::equal, first vs last byte differs",
            measure(samples(400_000), || differing_at(0), || differing_at(31), |candidate| {
                black_box(constant_time::equal(black_box(&expected), candidate));
            }),
        );
        report("constant_time::equal, equal vs unequal", measure(samples(400_000), || expected, random_bytes::<32>, |candidate| {
            black_box(constant_time::equal(black_box(&expected), candidate));
        }));
    }
    if wanted("HMAC-SHA256") {
        report("HMAC-SHA256 (Finished), key", measure(samples(100_000), || [0u8; 32], random_bytes::<32>, |key| {
            black_box(Hash::Sha256.mac(key, MESSAGE));
        }));
    }
    if wanted("AES-128-GCM") {
        report("AES-128-GCM seal, key", measure(samples(40_000), || AesGcm::new(&[0u8; 16]), || AesGcm::new(&random_bytes::<16>()), |cipher| {
            black_box(cipher.seal(&nonce, b"", MESSAGE));
        }));
        report("AES-128-GCM seal, plaintext", measure(samples(40_000), || [0u8; 64], random_bytes::<64>, |plaintext| {
            black_box(AesGcm::new(&[3u8; 16]).seal(&nonce, b"", plaintext));
        }));
        let cipher = AesGcm::new(&random_bytes::<16>());
        let sealed = cipher.seal(&nonce, b"", MESSAGE);
        report("AES-128-GCM open, tag wrong in first vs last byte", measure(samples(40_000), || with_tag_differing_at(&sealed, 0), || with_tag_differing_at(&sealed, 15), |forged| {
            black_box(cipher.open(&nonce, b"", forged));
        }));
    }
    if wanted("ChaCha20-Poly1305") {
        report("ChaCha20-Poly1305 seal, key", measure(samples(100_000), || [0u8; 32], random_bytes::<32>, |key| {
            black_box(chacha::seal(key, &nonce, b"", MESSAGE));
        }));
        let key = random_bytes::<32>();
        let sealed = chacha::seal(&key, &nonce, b"", MESSAGE);
        report("ChaCha20-Poly1305 open, tag wrong in first vs last byte", measure(samples(100_000), || with_tag_differing_at(&sealed, 0), || with_tag_differing_at(&sealed, 15), |forged| {
            black_box(chacha::open(&key, &nonce, b"", forged));
        }));
    }
    if wanted("X25519") {
        let peer = random_bytes::<32>();
        report("X25519, scalar", measure(samples(20_000), || [0u8; 32], random_bytes::<32>, |scalar| {
            black_box(x25519(scalar, &peer));
        }));
    }
    if wanted("P-256") {
        let one = {
            let mut scalar = [0u8; 32];
            scalar[31] = 1;
            scalar
        };
        report("P-256 scalar multiplication (public key), scalar", measure(samples(3_000), || one, random_bytes::<32>, |scalar| {
            black_box(Curve::p256().public_key(scalar));
        }));
        let peer = Curve::p256().public_key(&random_bytes::<32>()).expect("a random scalar is valid");
        report("P-256 ECDH, scalar", measure(samples(3_000), || one, random_bytes::<32>, |scalar| {
            black_box(Curve::p256().ecdh(scalar, &peer));
        }));
        let signing_key = P256Key::from_secret(&random_bytes::<32>()).expect("a random scalar is valid");
        report("P-256 ECDSA sign, message (so nonce)", measure(samples(2_000), || [0u8; 64], random_bytes::<64>, |message| {
            black_box(signing_key.sign_sha256(message));
        }));
        report("P-256 ECDSA sign, key", measure(samples(2_000), || P256Key::from_secret(&one).expect("one is a valid scalar"), || P256Key::from_secret(&random_bytes::<32>()).expect("a random scalar is valid"), |key| {
            black_box(key.sign_sha256(MESSAGE));
        }));
    }
    if wanted("Ed25519") {
        report("Ed25519 sign, key", measure(samples(10_000), || Ed25519Key::from_seed(&[0u8; 32]), || Ed25519Key::from_seed(&random_bytes::<32>()), |key| {
            black_box(key.sign(MESSAGE));
        }));
    }
}
