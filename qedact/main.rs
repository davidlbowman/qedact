//! qedact: finds PHI and PII that telemetry carries by accident, redacts it, reports where it
//! came from, and forwards the rest.
//!
//! It takes OTLP the three ways an OpenTelemetry SDK or Collector sends it: over HTTP as
//! protobuf or JSON on `/v1/traces`, `/v1/logs` and `/v1/metrics`, and over gRPC. It posts the
//! redacted request upstream as protobuf to the same path. Detection runs in the process: Presidio's pattern recognizers, ported, and two
//! BERT name models. Findings go upstream as logs of the service `qedact`.

mod findings;
mod log;
mod shipped;
mod redact;

use std::io;
use std::net::TcpStream;
use std::time::Duration;

use engine::Detector;
use http::{Client, Headers, Limits, Request, Response, Url};
use log::V;
use otlp::Signal;
use engine::Policy;

const USAGE: &str = "qedact: finds, redacts and reports PHI and PII in OTLP telemetry.

Settings, from the environment:
  QEDACT_UPSTREAM          where redacted telemetry goes, as http(s)://host:4318 (required)
  QEDACT_CA_FILE           PEM roots trusted for an https upstream (/etc/ssl/certs/ca-certificates.crt)
  QEDACT_UPSTREAM_CERT     a PEM chain to show an https upstream that asks (mTLS), with
  QEDACT_UPSTREAM_KEY        its PEM key, EC P-256 or Ed25519
  QEDACT_TLS_CERT          a PEM chain, leaf first, to serve OTLP over TLS, with
  QEDACT_TLS_KEY             its PEM key, EC P-256 or Ed25519 (both listeners; plain if unset)
  QEDACT_HEALTH_LISTEN     a plain-HTTP address for health checks only (127.0.0.1:13133)
  QEDACT_LISTEN            the address for OTLP/HTTP (0.0.0.0:4318)
  QEDACT_GRPC_LISTEN       the address for OTLP/gRPC, or off (0.0.0.0:4317)
  QEDACT_POLICY            the policy file (/etc/qedact/qedact.toml)
  QEDACT_MODELS            the folder the policy's model paths are in (/models)
  QEDACT_MODE              redact, or flag to report and forward unchanged (redact)
  QEDACT_UPSTREAM_HEADERS  headers for upstream, as k=v,k=v
  QEDACT_THREADS           HTTP connections served at once (16)
  QEDACT_GRPC_CONNECTIONS  gRPC connections served at once (64)
  QEDACT_CACHE             texts whose detections are kept (100000)
  QEDACT_TIMEOUT           seconds to wait for upstream (30)
  QEDACT_MAX_BODY_MIB      the largest request, after decompression (64)
  QEDACT_NO_FINDING_LOGS   set to send no findings upstream

qedact healthcheck exits 0 if the qedact on this host is ready.";

struct App {
    redact: bool,
    policy: Policy,
    detector: Detector,
    upstream: Client,
    base: String,
    headers: Headers,
    max_body: usize,
    finding_logs: bool,
    instance: String,
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

fn number(name: &str, default: usize) -> usize {
    let text = setting(name, &default.to_string());
    text.parse().unwrap_or_else(|_| fail(&format!("{name} must be a whole number, not {text}")))
}

fn fail(message: &str) -> ! {
    log::error(message, &[]);
    std::process::exit(2)
}

fn main() {
    if std::env::args().skip(1).any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    // For a container's health check, which has no shell or curl to do it with. It asks the
    // plain health listener, so it works the same with TLS on.
    let health = setting("QEDACT_HEALTH_LISTEN", "127.0.0.1:13133");
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let port = health.rsplit(':').next().unwrap_or("13133").to_string();
        let url = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap_or_else(|e| fail(&e));
        let ok = Client::new(&url, Duration::from_secs(5)).send("GET", "/readyz", &Headers::new(), b"").map_or(false, |r| r.status == 200);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let upstream = setting("QEDACT_UPSTREAM", "");
    if upstream.is_empty() {
        fail("QEDACT_UPSTREAM is required; see qedact --help");
    }
    let url = Url::parse(&upstream).unwrap_or_else(|e| fail(&format!("QEDACT_UPSTREAM: {e}")));
    let policy_path = setting("QEDACT_POLICY", "/etc/qedact/qedact.toml");
    let text = std::fs::read_to_string(&policy_path).unwrap_or_else(|e| fail(&format!("{policy_path}: {e}")));
    let policy = Policy::parse(&text).unwrap_or_else(|e| fail(&format!("{policy_path}: {e}")));
    let mode = setting("QEDACT_MODE", "redact");
    let redact = match mode.as_str() {
        "redact" => true,
        "flag" => false,
        _ => fail("QEDACT_MODE must be redact or flag"),
    };
    let mut headers = Headers::new();
    for pair in setting("QEDACT_UPSTREAM_HEADERS", "").split(',').filter(|p| !p.trim().is_empty()) {
        let Some((k, v)) = pair.split_once('=') else { fail("QEDACT_UPSTREAM_HEADERS takes k=v,k=v") };
        headers.add(k.trim(), v.trim());
    }
    let timeout = Duration::from_secs(number("QEDACT_TIMEOUT", 30) as u64);
    let models = setting("QEDACT_MODELS", "/models");
    let loading = std::time::Instant::now();
    let detector = Detector::new(&policy, &models, number("QEDACT_CACHE", 100_000)).unwrap_or_else(|e| fail(&e));
    log::info("models loaded", &[("models", V::S(&detector.model_names().join(","))), ("ms", V::N(loading.elapsed().as_millis() as u64))]);
    let app = App {
        redact,
        policy,
        detector,
        upstream: upstream_client(&url, timeout),
        base: url.path.trim_end_matches('/').to_string(),
        headers,
        max_body: number("QEDACT_MAX_BODY_MIB", 64) << 20,
        finding_logs: std::env::var("QEDACT_NO_FINDING_LOGS").map_or(true, |v| v.is_empty()),
        instance: setting("HOSTNAME", "qedact"),
    };
    let listen = setting("QEDACT_LISTEN", "0.0.0.0:4318");
    let tls = match (setting("QEDACT_TLS_CERT", ""), setting("QEDACT_TLS_KEY", "")) {
        (c, k) if c.is_empty() && k.is_empty() => None,
        (c, k) if !c.is_empty() && !k.is_empty() => {
            Some(http::ServerConfig::from_pem_files(&c, &k).unwrap_or_else(|e| fail(&format!("QEDACT_TLS_CERT and QEDACT_TLS_KEY: {e}"))))
        }
        _ => fail("QEDACT_TLS_CERT and QEDACT_TLS_KEY go together"),
    };
    // Each listener names its protocol by ALPN; gRPC clients insist on h2.
    let http_tls = tls.clone().map(|mut c| {
        c.alpn = vec![b"http/1.1".to_vec()];
        c
    });
    let grpc_tls = tls.map(|mut c| {
        c.alpn = vec![b"h2".to_vec()];
        c
    });
    if !redact {
        log::warn("flag mode: findings are reported, and the data is forwarded UNREDACTED", &[]);
    }
    let grpc_listen = setting("QEDACT_GRPC_LISTEN", "0.0.0.0:4317");
    log::info(
        "qedact is up",
        &[("listen", V::S(&listen)), ("grpc", V::S(&grpc_listen)), ("tls", V::B(http_tls.is_some())), ("health", V::S(&health)), ("upstream", V::S(&upstream))],
    );
    // Compressed bodies are read whole and then inflated, up to the same limit.
    let limits = Limits { max_head: 64 * 1024, max_body: app.max_body };
    let app = &app;
    let idle = Duration::from_secs(120);
    std::thread::scope(|s| {
        s.spawn(|| {
            let ok = |r: &Request| match r.path() {
                "/healthz" | "/readyz" => Response::text(200, "ok"),
                _ => Response::text(404, "health checks only"),
            };
            if let Err(e) = http::serve(&health, 2, Limits { max_head: 8 * 1024, max_body: 0 }, Duration::from_secs(10), ok) {
                fail(&format!("listen on {health}: {e}"));
            }
        });
        if grpc_listen != "off" {
            s.spawn(|| {
                let limits = grpc::Limits::new(app.max_body);
                let connections = number("QEDACT_GRPC_CONNECTIONS", 64);
                let handler = |call: &grpc::Call| export_grpc(app, call);
                let listener = std::net::TcpListener::bind(&grpc_listen).unwrap_or_else(|e| fail(&format!("listen on {grpc_listen}: {e}")));
                match &grpc_tls {
                    None => grpc::serve_on(&listener, connections, limits, idle, &|tcp: TcpStream| Ok(tcp), &grpc::OTLP_METHODS, handler),
                    Some(config) => grpc::serve_on(&listener, connections, limits, idle, &|tcp: TcpStream| accept_tls(tcp, config, idle), &grpc::OTLP_METHODS, handler),
                }
            });
        }
        let served = http::serve_with(&listen, number("QEDACT_THREADS", 16), limits, idle, http_tls.as_ref(), |request| handle(app, request));
        if let Err(e) = served {
            fail(&format!("listen on {listen}: {e}"));
        }
    });
}

/// The client for upstream: TLS for an `https://` URL, trusting `QEDACT_CA_FILE`, and showing
/// a client certificate if one is set.
fn upstream_client(url: &Url, timeout: Duration) -> Client {
    if !url.https {
        return Client::new(url, timeout);
    }
    let client_cert = match (setting("QEDACT_UPSTREAM_CERT", ""), setting("QEDACT_UPSTREAM_KEY", "")) {
        (c, k) if c.is_empty() && k.is_empty() => None,
        (c, k) if !c.is_empty() && !k.is_empty() => Some((c, k)),
        _ => fail("QEDACT_UPSTREAM_CERT and QEDACT_UPSTREAM_KEY go together"),
    };
    let settings = http::TlsSettings { ca_file: Some(setting("QEDACT_CA_FILE", http::DEFAULT_CA_FILE)), client_cert, server_name: None, alpn: Vec::new() };
    Client::with_tls(url, timeout, &settings).unwrap_or_else(|e| fail(&format!("QEDACT_UPSTREAM: {e}")))
}

/// A gRPC connection over TLS, as HTTP/2 takes it: halves that read and write apart.
struct Tls(tls::TlsStream<TcpStream>);

impl http2::Transport for Tls {
    type Reader = tls::TlsReader;
    type Writer = tls::TlsWriter;

    fn split(self) -> io::Result<(tls::TlsReader, tls::TlsWriter)> {
        self.0.split()
    }

    fn close(writer: &mut tls::TlsWriter) {
        writer.close()
    }
}

/// The TLS handshake for an accepted connection, given 10 seconds, so that slow handshakes
/// can't hold the listener's threads.
fn accept_tls(tcp: TcpStream, config: &http::ServerConfig, idle: Duration) -> io::Result<Tls> {
    let raw = tcp.try_clone()?;
    raw.set_read_timeout(Some(Duration::from_secs(10)))?;
    let stream = tls::TlsStream::accept(tcp, config).map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
    raw.set_read_timeout(Some(idle))?;
    Ok(Tls(stream))
}

/// Why a request wasn't forwarded: a status, as HTTP gives it, and the reason.
struct Refused {
    status: u16,
    reason: String,
}

fn refused(status: u16, reason: &str) -> Refused {
    Refused { status, reason: reason.to_string() }
}

/// One OTLP gRPC call, through the same pipeline as HTTP.
fn export_grpc(app: &App, call: &grpc::Call) -> Result<Vec<u8>, grpc::Status> {
    let signal = match call.path.as_str() {
        grpc::OTLP_TRACES => Signal::Traces,
        grpc::OTLP_LOGS => Signal::Logs,
        _ => Signal::Metrics,
    };
    let status = |code, why: &str| Err(grpc::Status::new(code, why));
    match export(app, signal, &call.message) {
        Ok(r) if r.status / 100 == 2 => Ok(otlp::encode_response(None)),
        // As OTLP maps HTTP to gRPC: what a retry can fix is UNAVAILABLE, which clients retry.
        Ok(r) => match r.status {
            401 => status(grpc::code::UNAUTHENTICATED, "the next hop refused qedact's credentials"),
            403 => status(grpc::code::PERMISSION_DENIED, "the next hop refused the request"),
            429 | 502 | 503 | 504 => status(grpc::code::UNAVAILABLE, "the next hop is busy or unavailable"),
            _ => status(grpc::code::INVALID_ARGUMENT, &format!("the next hop answered {}", r.status)),
        },
        Err(r) => match r.status {
            400 => status(grpc::code::INVALID_ARGUMENT, &r.reason),
            413 => status(grpc::code::RESOURCE_EXHAUSTED, &r.reason),
            _ => status(grpc::code::UNAVAILABLE, &r.reason),
        },
    }
}

fn handle(app: &App, request: &Request) -> Response {
    let signal = match (request.method.as_str(), request.path()) {
        ("POST", "/v1/traces") => Signal::Traces,
        ("POST", "/v1/logs") => Signal::Logs,
        ("POST", "/v1/metrics") => Signal::Metrics,
        ("GET", "/healthz") | ("GET", "/readyz") => return Response::text(200, "ok"),
        (_, "/v1/traces") | (_, "/v1/logs") | (_, "/v1/metrics") => return Response::text(405, "use POST"),
        _ => return Response::text(404, "not found"),
    };
    let content_type = request.headers.get("Content-Type").unwrap_or("");
    let json = content_type.starts_with("application/json");
    if !json && !content_type.starts_with("application/x-protobuf") {
        return Response::text(415, "qedact accepts OTLP/HTTP as protobuf or JSON");
    }
    let body = match request.headers.get("Content-Encoding").map(|e| e.trim()) {
        None | Some("") | Some("identity") => request.body.clone(),
        Some("gzip") => match gzip::decompress(&request.body, app.max_body) {
            Ok(b) => b,
            Err(gzip::Error::TooLarge) => return Response::text(413, "body too large"),
            Err(gzip::Error::Invalid) => return Response::text(400, "bad gzip"),
        },
        Some(other) => return Response::text(415, &format!("unsupported Content-Encoding {other}")),
    };
    // JSON becomes the same protobuf, so everything after this is one path.
    let body = if json {
        match otlp::json::decode(signal, &body) {
            Ok(b) => b,
            Err(e) => {
                let reason = not_otlp(e);
                log::warn("refused a request that isn't OTLP/JSON", &[("signal", V::S(signal.name())), ("reason", V::S(reason))]);
                return Response::text(400, &format!("not OTLP/JSON: {reason}"));
            }
        }
    } else {
        body
    };
    match export(app, signal, &body) {
        Ok(upstream) if json && upstream.status / 100 == 2 => {
            Response::new(upstream.status, "application/json", otlp::json::encode_response(signal, None).into_bytes())
        }
        Ok(upstream) => pass_back(upstream),
        Err(r) => {
            let mut response = Response::text(r.status, &r.reason);
            if r.status == 503 {
                response.headers.add("Retry-After", "5");
            }
            response
        }
    }
}

fn not_otlp(e: otlp::Error) -> &'static str {
    match e {
        otlp::Error::Malformed(why) => why,
        otlp::Error::TooDeep => "values nested too deeply",
    }
}

/// The pipeline every request takes, however it came: read the protobuf, detect, redact,
/// forward, and report findings once upstream has taken the data. Upstream's answer, or why
/// nothing was forwarded.
fn export(app: &App, signal: Signal, body: &[u8]) -> Result<Response, Refused> {
    let mut collect = redact::Collect::new(&app.policy);
    if let Err(e) = otlp::rewrite(signal, body, &mut collect) {
        let reason = not_otlp(e);
        log::warn("refused a request that isn't OTLP", &[("signal", V::S(signal.name())), ("reason", V::S(reason))]);
        return Err(refused(400, &format!("not OTLP: {reason}")));
    }
    let (hits, stats) = app.detector.analyze(&collect.texts, &app.policy);
    let mut apply = redact::Apply::new(&app.policy, collect.texts, hits, app.redact);
    let Ok(redacted) = otlp::rewrite(signal, body, &mut apply) else {
        return Err(refused(500, "the second walk failed"));
    };

    let response = match forward(app, signal, &redacted) {
        Ok(r) => r,
        Err(e) => {
            log::error("forwarding failed", &[("signal", V::S(signal.name())), ("error", V::S(&e))]);
            return Err(refused(503, "the next hop is unavailable"));
        }
    };
    let count: u64 = apply.findings.values().map(|f| f.count).sum();
    log::info(
        "request",
        &[
            ("signal", V::S(signal.name())),
            ("texts", V::N((stats.cached + stats.analyzed) as u64)),
            ("analyzed", V::N(stats.analyzed as u64)),
            ("cached", V::N(stats.cached as u64)),
            ("detect_ms", V::N(stats.elapsed.as_millis() as u64)),
            ("redactions", V::N(count)),
            ("upstream", V::N(response.status as u64)),
        ],
    );
    if response.status / 100 == 2 && !apply.findings.is_empty() {
        report(app, &apply.findings);
    }
    Ok(response)
}

fn forward(app: &App, signal: Signal, body: &[u8]) -> Result<Response, String> {
    let mut headers = app.headers.clone();
    headers.add("Content-Type", "application/x-protobuf");
    headers.add("Content-Encoding", "gzip");
    let compressed = gzip::compress(body, 1);
    let path = format!("{}/v1/{}", app.base, signal.name());
    app.upstream.send("POST", &path, &headers, &compressed).map_err(|e| e.to_string())
}

/// Upstream's answer, for the sender: its status, type, retry hint and body.
fn pass_back(upstream: Response) -> Response {
    let content_type = upstream.headers.get("Content-Type").unwrap_or("").to_string();
    let mut out = Response::new(upstream.status, &content_type, upstream.body.clone());
    if let Some(retry) = upstream.headers.get("Retry-After") {
        out.headers.add("Retry-After", retry);
    }
    out
}

fn report(app: &App, found: &std::collections::BTreeMap<redact::Where, redact::Finding>) {
    for (at, f) in found {
        log::warn(
            if app.redact { "redacted" } else { "found" },
            &[
                ("finding", V::B(true)),
                ("entity", V::S(&at.entity)),
                ("field", V::S(&at.field)),
                ("detector", V::S(&at.detector)),
                ("service", V::S(&at.service)),
                ("code", V::S(&at.code)),
                ("count", V::N(f.count)),
                ("trace_id", V::S(&f.trace_id)),
            ],
        );
    }
    if !app.finding_logs {
        return;
    }
    let body = findings::request(found, &app.instance, log::now_nanos(), app.redact);
    match forward(app, Signal::Logs, &body) {
        Ok(r) if r.status / 100 == 2 => {}
        Ok(r) => log::error("sending findings failed", &[("status", V::N(r.status as u64))]),
        Err(e) => log::error("sending findings failed", &[("error", V::S(&e))]),
    }
}
