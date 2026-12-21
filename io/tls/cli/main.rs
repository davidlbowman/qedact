//! `cli client HOST PORT [options]` makes a TLS 1.3 connection, sends an HTTP GET (or a line
//! of text with `--echo`), and prints what was negotiated and the response's first line.
//! `cli server PORT CHAIN KEY [options]` answers each connection by echoing a line back.
//!
//! Options: `--ca FILE` (default /etc/ssl/certs/ca-certificates.crt), `--sni NAME`,
//! `--alpn P` (repeatable), `--suite 1301|1302|1303`, `--group x25519|p256|none`,
//! `--cert FILE --key FILE` (client certificate), `--path /`, `--echo TEXT`, `--count N`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use tls::client::{SECP256R1, X25519};
use tls::{CertifiedKey, ClientConfig, RootStore, ServerConfig, TlsStream};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn all(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..args.len() {
        if args[i] == name && i + 1 < args.len() {
            out.push(args[i + 1].clone());
        }
    }
    out
}

fn suite(s: &str) -> u16 {
    u16::from_str_radix(s, 16).unwrap_or(0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(|s| s.as_str()) {
        Some("client") => client(&args[2..]),
        Some("server") => server(&args[2..]),
        Some("bench") => bench(),
        _ => {
            eprintln!("usage: cli client HOST PORT [options] | cli server PORT CHAIN KEY [options]");
            2
        }
    };
    std::process::exit(code);
}

fn client(args: &[String]) -> i32 {
    let host = args[0].clone();
    let port: u16 = args[1].parse().unwrap();
    let ca = arg(args, "--ca").unwrap_or_else(|| "/etc/ssl/certs/ca-certificates.crt".to_string());
    let roots = match RootStore::from_pem_file(&ca) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut config = ClientConfig::new(Arc::new(roots));
    config.alpn = all(args, "--alpn").into_iter().map(|a| a.into_bytes()).collect();
    if let Some(s) = arg(args, "--suite") {
        config.suites = vec![suite(&s)];
    }
    match arg(args, "--group").as_deref() {
        Some("x25519") => config.key_share_groups = vec![X25519],
        Some("p256") => config.key_share_groups = vec![SECP256R1],
        Some("none") => config.key_share_groups = vec![],
        _ => {}
    }
    if let (Some(c), Some(k)) = (arg(args, "--cert"), arg(args, "--key")) {
        match CertifiedKey::from_pem_files(&c, &k) {
            Ok(ck) => config.client_cert = Some(ck),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    }
    let name = arg(args, "--sni").unwrap_or_else(|| host.clone());
    let count: usize = arg(args, "--count").and_then(|c| c.parse().ok()).unwrap_or(1);
    for _ in 0..count {
        let socket = match TcpStream::connect((host.as_str(), port)) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("connect: {e}");
                return 1;
            }
        };
        socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let start = std::time::Instant::now();
        let mut tls = match TlsStream::connect(socket, &name, &config) {
            Ok(t) => t,
            Err(e) => {
                println!("HANDSHAKE FAILED: {e}");
                return 1;
            }
        };
        let took = start.elapsed();
        let alpn = tls.alpn().map(|a| String::from_utf8_lossy(a).to_string()).unwrap_or_else(|| "-".to_string());
        println!(
            "OK suite={} group={:#06x} alpn={} handshake_ms={} chain={}",
            tls.cipher_suite().unwrap_or("?"),
            tls.group(),
            alpn,
            took.as_millis(),
            tls.peer_certificates().len()
        );
        if let Some(text) = arg(args, "--echo") {
            tls.write_all(format!("{text}\n").as_bytes()).unwrap();
            let mut buf = vec![0u8; text.len() + 1];
            if let Err(e) = tls.read_exact(&mut buf) {
                println!("READ FAILED: {e}");
                return 1;
            }
            println!("ECHO {}", String::from_utf8_lossy(&buf).trim_end());
            let _ = tls.close();
        } else {
            let path = arg(args, "--path").unwrap_or_else(|| "/".to_string());
            let request = format!("GET {path} HTTP/1.1\r\nHost: {name}\r\nUser-Agent: tls-test\r\nAccept: */*\r\nConnection: close\r\n\r\n");
            tls.write_all(request.as_bytes()).unwrap();
            let mut response = Vec::new();
            let mut buf = [0u8; 16384];
            loop {
                match tls.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => response.extend_from_slice(&buf[..n]),
                    Err(e) => {
                        if response.is_empty() {
                            println!("READ FAILED: {e}");
                            return 1;
                        }
                        println!("(read ended: {e})");
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&response);
            println!("RESPONSE {} ({} bytes)", text.lines().next().unwrap_or(""), response.len());
        }
    }
    0
}

fn server(args: &[String]) -> i32 {
    let port: u16 = args[0].parse().unwrap();
    let mut config = match ServerConfig::from_pem_files(&args[1], &args[2]) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    config.alpn = all(args, "--alpn").into_iter().map(|a| a.into_bytes()).collect();
    if let Some(s) = arg(args, "--suite") {
        config.suites = vec![suite(&s)];
    }
    let count: usize = arg(args, "--count").and_then(|c| c.parse().ok()).unwrap_or(usize::MAX);
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    eprintln!("listening on {port}");
    let mut served = 0;
    while served < count {
        let Ok((socket, _)) = listener.accept() else { continue };
        served += 1;
        socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let mut tls = match TlsStream::accept(socket, &config) {
            Ok(t) => t,
            Err(e) => {
                println!("HANDSHAKE FAILED: {e}");
                continue;
            }
        };
        println!("OK suite={} group={:#06x} sni={}", tls.cipher_suite().unwrap_or("?"), tls.group(), tls.server_name().unwrap_or("-"));
        // Echo each line, until the client closes or sends "quit".
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while let Ok(1) = tls.read(&mut byte) {
            line.push(byte[0]);
            if byte[0] == b'\n' {
                if line.starts_with(b"quit") {
                    break;
                }
                let _ = tls.write_all(&line);
                line.clear();
            }
        }
        let _ = tls.close();
    }
    0
}

/// Throughput of each AEAD, and the cost of the public-key steps of a handshake.
fn bench() -> i32 {
    use crypto::aes::AesGcm;
    use std::time::Instant;
    let data = vec![7u8; 16384];
    let nonce = [1u8; 12];
    let rounds = 2000;
    let gcm128 = AesGcm::new(&[3u8; 16]);
    let gcm256 = AesGcm::new(&[3u8; 32]);
    let key = [5u8; 32];
    let t = Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(gcm128.seal(&nonce, b"", &data));
    }
    let mbps = |e: Duration| (rounds * data.len()) as f64 / e.as_secs_f64() / 1e6;
    println!("AES-128-GCM seal: {:.0} MB/s", mbps(t.elapsed()));
    let t = Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(gcm256.seal(&nonce, b"", &data));
    }
    println!("AES-256-GCM seal: {:.0} MB/s", mbps(t.elapsed()));
    let t = Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(crypto::chacha::seal(&key, &nonce, b"", &data));
    }
    println!("ChaCha20-Poly1305 seal: {:.0} MB/s", mbps(t.elapsed()));
    let t = Instant::now();
    for _ in 0..100 {
        std::hint::black_box(crypto::curve25519::x25519_base(&key));
    }
    println!("X25519: {:.2} ms", t.elapsed().as_secs_f64() * 10.0);
    let p256 = crypto::ec::Curve::p256();
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(p256.public_key(&key));
    }
    println!("P-256 scalar multiplication: {:.2} ms", t.elapsed().as_secs_f64() * 50.0);
    let signer = crypto::ec::P256Key::from_secret(&key).unwrap();
    let t = Instant::now();
    let mut sig = Vec::new();
    for _ in 0..20 {
        sig = signer.sign_sha256(b"message");
    }
    println!("ECDSA P-256 sign: {:.2} ms", t.elapsed().as_secs_f64() * 50.0);
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(crypto::ec::ecdsa_verify_der(p256, crypto::ec::Hash::Sha256, &signer.public, b"message", &sig));
    }
    println!("ECDSA P-256 verify: {:.2} ms", t.elapsed().as_secs_f64() * 50.0);
    let ed = crypto::curve25519::Ed25519Key::from_seed(&key);
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(ed.sign(b"message"));
    }
    println!("Ed25519 sign: {:.2} ms", t.elapsed().as_secs_f64() * 50.0);
    0
}
