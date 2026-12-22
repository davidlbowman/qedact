use crypto::aes::AesGcm;
use crypto::curve25519::{x25519_base, Ed25519Key};
use crypto::ec::{ecdsa_verify_der, Curve, P256Key};
use crypto::sha2::Hash;
use std::hint::black_box;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls::{CertifiedKey, ClientConfig, RootStore, ServerConfig, TlsStream, SECP256R1, X25519};

const USAGE: &str = "usage: cli client HOST PORT [options] | cli server PORT CHAIN KEY [options] | cli bench

client: makes a TLS 1.3 connection, sends an HTTP GET (or a line with --echo), and prints what was
negotiated and the response's first line.
server: answers each connection by echoing lines back, until the client sends quit.

options: --ca FILE (/etc/ssl/certs/ca-certificates.crt), --sni NAME, --alpn PROTOCOL (repeatable),
--suite 1301|1302|1303, --group x25519|p256|none, --cert FILE --key FILE, --path /, --echo TEXT,
--count N";

const DEFAULT_CA_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";
const SOCKET_TIMEOUT_SECONDS: u64 = 15;
const QUIT: &[u8] = b"quit";

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|arg| arg == name).and_then(|index| args.get(index + 1).cloned())
}

fn repeated_option(args: &[String], name: &str) -> Vec<String> {
    args.windows(2).filter(|pair| pair[0] == name).map(|pair| pair[1].clone()).collect()
}

fn alpn_protocols(args: &[String]) -> Vec<Vec<u8>> {
    repeated_option(args, "--alpn").into_iter().map(String::into_bytes).collect()
}

fn suite_id(hex_digits: &str) -> u16 {
    u16::from_str_radix(hex_digits, 16).unwrap_or(0)
}

fn count(args: &[String], default: usize) -> usize {
    option(args, "--count").and_then(|count| count.parse().ok()).unwrap_or(default)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("client") => run_client(&args[2..]),
        Some("server") => run_server(&args[2..]),
        Some("bench") => {
            bench();
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(message) = result {
        println!("{message}");
        std::process::exit(1);
    }
}

fn client_config(args: &[String]) -> Result<ClientConfig, String> {
    let ca_file = option(args, "--ca").unwrap_or_else(|| DEFAULT_CA_FILE.to_string());
    let mut config = ClientConfig::new(Arc::new(RootStore::from_pem_file(&ca_file).map_err(|error| error.to_string())?));
    config.alpn = alpn_protocols(args);
    if let Some(suite) = option(args, "--suite") {
        config.suites = vec![suite_id(&suite)];
    }
    match option(args, "--group").as_deref() {
        Some("x25519") => config.key_share_groups = vec![X25519],
        Some("p256") => config.key_share_groups = vec![SECP256R1],
        Some("none") => config.key_share_groups = vec![],
        _ => {}
    }
    if let (Some(chain), Some(key)) = (option(args, "--cert"), option(args, "--key")) {
        config.client_certificate = Some(CertifiedKey::from_pem_files(&chain, &key).map_err(|error| error.to_string())?);
    }
    Ok(config)
}

fn run_client(args: &[String]) -> Result<(), String> {
    let host = args[0].clone();
    let port: u16 = args[1].parse().map_err(|_| format!("bad port {}", args[1]))?;
    let config = client_config(args)?;
    let server_name = option(args, "--sni").unwrap_or_else(|| host.clone());
    for _ in 0..count(args, 1) {
        let socket = TcpStream::connect((host.as_str(), port)).map_err(|error| format!("connect: {error}"))?;
        socket.set_read_timeout(Some(Duration::from_secs(SOCKET_TIMEOUT_SECONDS))).unwrap();
        let started = Instant::now();
        let mut stream = TlsStream::connect(socket, &server_name, &config).map_err(|error| format!("HANDSHAKE FAILED: {error}"))?;
        let handshake_time = started.elapsed();
        let alpn = stream.alpn().map_or_else(|| "-".to_string(), |protocol| String::from_utf8_lossy(protocol).to_string());
        println!(
            "OK suite={} group={:#06x} alpn={} handshake_ms={} chain={}",
            stream.cipher_suite().unwrap_or("?"),
            stream.key_exchange_group(),
            alpn,
            handshake_time.as_millis(),
            stream.peer_certificates().len()
        );
        match option(args, "--echo") {
            Some(text) => echo_once(&mut stream, &text)?,
            None => fetch(&mut stream, &server_name, &option(args, "--path").unwrap_or_else(|| "/".to_string()))?,
        }
    }
    Ok(())
}

fn echo_once(stream: &mut TlsStream<TcpStream>, text: &str) -> Result<(), String> {
    stream.write_all(format!("{text}\n").as_bytes()).unwrap();
    let mut echoed = vec![0u8; text.len() + 1];
    stream.read_exact(&mut echoed).map_err(|error| format!("READ FAILED: {error}"))?;
    println!("ECHO {}", String::from_utf8_lossy(&echoed).trim_end());
    let _ = stream.close();
    Ok(())
}

fn fetch(stream: &mut TlsStream<TcpStream>, server_name: &str, path: &str) -> Result<(), String> {
    let request = format!("GET {path} HTTP/1.1\r\nHost: {server_name}\r\nUser-Agent: tls-test\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let mut chunk = [0u8; 16384];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => response.extend_from_slice(&chunk[..count]),
            Err(error) if response.is_empty() => return Err(format!("READ FAILED: {error}")),
            Err(error) => {
                println!("(read ended: {error})");
                break;
            }
        }
    }
    let status_line = String::from_utf8_lossy(&response).lines().next().unwrap_or("").to_string();
    println!("RESPONSE {status_line} ({} bytes)", response.len());
    Ok(())
}

fn run_server(args: &[String]) -> Result<(), String> {
    let port: u16 = args[0].parse().map_err(|_| format!("bad port {}", args[0]))?;
    let mut config = ServerConfig::from_pem_files(&args[1], &args[2]).map_err(|error| error.to_string())?;
    config.alpn = alpn_protocols(args);
    if let Some(suite) = option(args, "--suite") {
        config.suites = vec![suite_id(&suite)];
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|error| error.to_string())?;
    eprintln!("listening on {port}");
    let mut served = 0;
    while served < count(args, usize::MAX) {
        let Ok((socket, _)) = listener.accept() else { continue };
        served += 1;
        socket.set_read_timeout(Some(Duration::from_secs(SOCKET_TIMEOUT_SECONDS))).unwrap();
        match TlsStream::accept(socket, &config) {
            Ok(mut stream) => {
                println!("OK suite={} group={:#06x} sni={}", stream.cipher_suite().unwrap_or("?"), stream.key_exchange_group(), stream.server_name().unwrap_or("-"));
                echo_lines_until_quit(&mut stream);
                let _ = stream.close();
            }
            Err(error) => println!("HANDSHAKE FAILED: {error}"),
        }
    }
    Ok(())
}

fn echo_lines_until_quit(stream: &mut TlsStream<TcpStream>) {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while let Ok(1) = stream.read(&mut byte) {
        line.push(byte[0]);
        if byte[0] == b'\n' {
            if line.starts_with(QUIT) {
                return;
            }
            let _ = stream.write_all(&line);
            line.clear();
        }
    }
}

fn milliseconds_each(rounds: u32, run: impl Fn()) -> f64 {
    let started = Instant::now();
    for _ in 0..rounds {
        run();
    }
    started.elapsed().as_secs_f64() * 1000.0 / rounds as f64
}

fn bench() {
    let record = vec![7u8; 16384];
    let nonce = [1u8; 12];
    let key = [5u8; 32];
    let aes128 = AesGcm::new(&[3u8; 16]);
    let aes256 = AesGcm::new(&[3u8; 32]);
    let rounds = 2000;
    let megabytes_per_second = |milliseconds_per_record: f64| record.len() as f64 / milliseconds_per_record / 1000.0;
    println!("AES-128-GCM seal: {:.0} MB/s", megabytes_per_second(milliseconds_each(rounds, || drop(black_box(aes128.seal(&nonce, b"", &record))))));
    println!("AES-256-GCM seal: {:.0} MB/s", megabytes_per_second(milliseconds_each(rounds, || drop(black_box(aes256.seal(&nonce, b"", &record))))));
    println!("ChaCha20-Poly1305 seal: {:.0} MB/s", megabytes_per_second(milliseconds_each(rounds, || drop(black_box(crypto::chacha::seal(&key, &nonce, b"", &record))))));
    println!("X25519: {:.2} ms", milliseconds_each(100, || drop(black_box(x25519_base(&key)))));
    let p256 = Curve::p256();
    println!("P-256 scalar multiplication: {:.2} ms", milliseconds_each(20, || drop(black_box(p256.public_key(&key)))));
    let signer = P256Key::from_secret(&key).unwrap();
    println!("ECDSA P-256 sign: {:.2} ms", milliseconds_each(20, || drop(black_box(signer.sign_sha256(b"message")))));
    let signature = signer.sign_sha256(b"message");
    println!("ECDSA P-256 verify: {:.2} ms", milliseconds_each(20, || drop(black_box(ecdsa_verify_der(p256, Hash::Sha256, &signer.public, b"message", &signature)))));
    let ed25519 = Ed25519Key::from_seed(&key);
    println!("Ed25519 sign: {:.2} ms", milliseconds_each(20, || drop(black_box(ed25519.sign(b"message")))));
}
