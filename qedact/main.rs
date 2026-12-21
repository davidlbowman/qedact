mod findings;
mod log;
#[cfg(test)]
mod shipped_policy_tests;

use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use engine::{Detector, Policy};
use http::{Client, Headers, Limits, Request, Response, ServerConfig, Url};
use log::Field;
use otlp::Signal;
use redaction::{Findings, Mode, RedactionError};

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

const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const RETRY_AFTER_SECONDS_WHEN_UPSTREAM_IS_DOWN: &str = "5";
const GZIP_LEVEL_FOR_UPSTREAM: u8 = 1;

struct App {
    mode: Mode,
    policy: Policy,
    detector: Detector,
    upstream: Client,
    upstream_base_path: String,
    upstream_headers: Headers,
    max_body: usize,
    sends_finding_logs: bool,
    instance: String,
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|value| !value.is_empty()).unwrap_or_else(|| default.to_string())
}

fn number_setting(name: &str, default: usize) -> usize {
    let text = setting(name, &default.to_string());
    text.parse().unwrap_or_else(|_| fail(&format!("{name} must be a whole number, not {text}")))
}

fn paired_settings(first: &str, second: &str) -> Option<(String, String)> {
    match (setting(first, ""), setting(second, "")) {
        (one, other) if one.is_empty() && other.is_empty() => None,
        (one, other) if !one.is_empty() && !other.is_empty() => Some((one, other)),
        _ => fail(&format!("{first} and {second} go together")),
    }
}

fn fail(message: &str) -> ! {
    log::error(message, &[]);
    std::process::exit(2)
}

fn main() {
    if std::env::args().skip(1).any(|argument| argument == "-h" || argument == "--help") {
        println!("{USAGE}");
        return;
    }
    let health_listen = setting("QEDACT_HEALTH_LISTEN", "127.0.0.1:13133");
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(if health_listener_is_ready(&health_listen) { 0 } else { 1 });
    }
    let upstream = setting("QEDACT_UPSTREAM", "");
    if upstream.is_empty() {
        fail("QEDACT_UPSTREAM is required; see qedact --help");
    }
    let upstream_url = Url::parse(&upstream).unwrap_or_else(|error| fail(&format!("QEDACT_UPSTREAM: {error}")));
    let policy = load_policy();
    let detector = load_detector(&policy);
    let app = App {
        mode: mode_setting(),
        policy,
        detector,
        upstream: upstream_client(&upstream_url),
        upstream_base_path: upstream_url.path.trim_end_matches('/').to_string(),
        upstream_headers: upstream_headers(),
        max_body: number_setting("QEDACT_MAX_BODY_MIB", 64) << 20,
        sends_finding_logs: std::env::var("QEDACT_NO_FINDING_LOGS").map_or(true, |value| value.is_empty()),
        instance: setting("HOSTNAME", "qedact"),
    };
    let http_listen = setting("QEDACT_LISTEN", "0.0.0.0:4318");
    let grpc_listen = setting("QEDACT_GRPC_LISTEN", "0.0.0.0:4317");
    let tls = paired_settings("QEDACT_TLS_CERT", "QEDACT_TLS_KEY").map(|(certificate, key)| {
        ServerConfig::from_pem_files(&certificate, &key).unwrap_or_else(|error| fail(&format!("QEDACT_TLS_CERT and QEDACT_TLS_KEY: {error}")))
    });
    let http_tls = tls.clone().map(|config| with_alpn(config, b"http/1.1"));
    let grpc_tls = tls.map(|config| with_alpn(config, b"h2"));
    if app.mode == Mode::Flag {
        log::warn("flag mode: findings are reported, and the data is forwarded UNREDACTED", &[]);
    }
    log::info(
        "qedact is up",
        &[
            ("listen", Field::Text(&http_listen)),
            ("grpc", Field::Text(&grpc_listen)),
            ("tls", Field::Flag(http_tls.is_some())),
            ("health", Field::Text(&health_listen)),
            ("upstream", Field::Text(&upstream)),
        ],
    );
    let app = &app;
    std::thread::scope(|scope| {
        scope.spawn(|| serve_health(&health_listen));
        if grpc_listen != "off" {
            scope.spawn(|| serve_grpc(app, &grpc_listen, grpc_tls.as_ref()));
        }
        serve_http(app, &http_listen, http_tls.as_ref());
    });
}

fn health_listener_is_ready(health_listen: &str) -> bool {
    let port = health_listen.rsplit(':').next().unwrap_or("13133");
    let url = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap_or_else(|error| fail(&error));
    Client::new(&url, Duration::from_secs(5)).send("GET", "/readyz", &Headers::new(), b"").map_or(false, |response| response.status == 200)
}

fn mode_setting() -> Mode {
    match setting("QEDACT_MODE", "redact").as_str() {
        "redact" => Mode::Redact,
        "flag" => Mode::Flag,
        _ => fail("QEDACT_MODE must be redact or flag"),
    }
}

fn load_policy() -> Policy {
    let path = setting("QEDACT_POLICY", "/etc/qedact/qedact.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
    Policy::parse(&text).unwrap_or_else(|error| fail(&format!("{path}: {error}")))
}

fn load_detector(policy: &Policy) -> Detector {
    let started = Instant::now();
    let detector = Detector::new(policy, &setting("QEDACT_MODELS", "/models"), number_setting("QEDACT_CACHE", 100_000))
        .unwrap_or_else(|error| fail(&error));
    log::info(
        "models loaded",
        &[("models", Field::Text(&detector.model_names().join(","))), ("ms", Field::Number(started.elapsed().as_millis() as u64))],
    );
    detector
}

fn upstream_headers() -> Headers {
    let mut headers = Headers::new();
    for pair in setting("QEDACT_UPSTREAM_HEADERS", "").split(',').filter(|pair| !pair.trim().is_empty()) {
        let Some((name, value)) = pair.split_once('=') else { fail("QEDACT_UPSTREAM_HEADERS takes k=v,k=v") };
        headers.add(name.trim(), value.trim());
    }
    headers
}

fn with_alpn(mut config: ServerConfig, protocol: &[u8]) -> ServerConfig {
    config.alpn = vec![protocol.to_vec()];
    config
}

fn upstream_client(url: &Url) -> Client {
    let timeout = Duration::from_secs(number_setting("QEDACT_TIMEOUT", 30) as u64);
    if !url.https {
        return Client::new(url, timeout);
    }
    let settings = http::TlsSettings {
        ca_file: Some(setting("QEDACT_CA_FILE", http::DEFAULT_CA_FILE)),
        client_cert: paired_settings("QEDACT_UPSTREAM_CERT", "QEDACT_UPSTREAM_KEY"),
        server_name: None,
        alpn: Vec::new(),
    };
    Client::with_tls(url, timeout, &settings).unwrap_or_else(|error| fail(&format!("QEDACT_UPSTREAM: {error}")))
}

fn serve_health(listen: &str) {
    let answer = |request: &Request| match request.path() {
        "/healthz" | "/readyz" => Response::text(200, "ok"),
        _ => Response::text(404, "health checks only"),
    };
    if let Err(error) = http::serve(listen, 2, Limits { max_head: 8 * 1024, max_body: 0 }, Duration::from_secs(10), answer) {
        fail(&format!("listen on {listen}: {error}"));
    }
}

fn serve_grpc(app: &App, listen: &str, tls: Option<&ServerConfig>) {
    let limits = grpc::Limits::new(app.max_body);
    let connections = number_setting("QEDACT_GRPC_CONNECTIONS", 64);
    let handler = |call: &grpc::Call| export_grpc(app, call);
    let listener = TcpListener::bind(listen).unwrap_or_else(|error| fail(&format!("listen on {listen}: {error}")));
    match tls {
        None => grpc::serve_on(&listener, connections, limits, IDLE_CONNECTION_TIMEOUT, &|tcp: TcpStream| Ok(tcp), &grpc::OTLP_METHODS, handler),
        Some(config) => grpc::serve_on(
            &listener,
            connections,
            limits,
            IDLE_CONNECTION_TIMEOUT,
            &|tcp: TcpStream| accept_tls(tcp, config),
            &grpc::OTLP_METHODS,
            handler,
        ),
    }
}

fn serve_http(app: &App, listen: &str, tls: Option<&ServerConfig>) {
    let limits = Limits { max_head: 64 * 1024, max_body: app.max_body };
    let served = http::serve_with(listen, number_setting("QEDACT_THREADS", 16), limits, IDLE_CONNECTION_TIMEOUT, tls, |request| handle_http(app, request));
    if let Err(error) = served {
        fail(&format!("listen on {listen}: {error}"));
    }
}

struct TlsTransport(tls::TlsStream<TcpStream>);

impl http2::Transport for TlsTransport {
    type Reader = tls::TlsReader;
    type Writer = tls::TlsWriter;

    fn split(self) -> io::Result<(tls::TlsReader, tls::TlsWriter)> {
        self.0.split()
    }

    fn close(writer: &mut tls::TlsWriter) {
        writer.close()
    }
}

fn accept_tls(tcp: TcpStream, config: &ServerConfig) -> io::Result<TlsTransport> {
    let socket = tcp.try_clone()?;
    socket.set_read_timeout(Some(TLS_HANDSHAKE_TIMEOUT))?;
    let stream = tls::TlsStream::accept(tcp, config).map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))?;
    socket.set_read_timeout(Some(IDLE_CONNECTION_TIMEOUT))?;
    Ok(TlsTransport(stream))
}

struct Refusal {
    http_status: u16,
    reason: String,
}

fn refusal(http_status: u16, reason: &str) -> Refusal {
    Refusal { http_status, reason: reason.to_string() }
}

fn grpc_status_for_upstream(http_status: u16) -> grpc::Status {
    match http_status {
        401 => grpc::Status::new(grpc::code::UNAUTHENTICATED, "the next hop refused qedact's credentials"),
        403 => grpc::Status::new(grpc::code::PERMISSION_DENIED, "the next hop refused the request"),
        429 | 502 | 503 | 504 => grpc::Status::new(grpc::code::UNAVAILABLE, "the next hop is busy or unavailable"),
        _ => grpc::Status::new(grpc::code::INVALID_ARGUMENT, &format!("the next hop answered {http_status}")),
    }
}

fn grpc_status_for_refusal(refusal: &Refusal) -> grpc::Status {
    let code = match refusal.http_status {
        400 => grpc::code::INVALID_ARGUMENT,
        413 => grpc::code::RESOURCE_EXHAUSTED,
        _ => grpc::code::UNAVAILABLE,
    };
    grpc::Status::new(code, &refusal.reason)
}

fn export_grpc(app: &App, call: &grpc::Call) -> Result<Vec<u8>, grpc::Status> {
    let signal = match call.path.as_str() {
        grpc::OTLP_TRACES => Signal::Traces,
        grpc::OTLP_LOGS => Signal::Logs,
        _ => Signal::Metrics,
    };
    match export(app, signal, &call.message) {
        Ok(upstream) if is_success(upstream.status) => Ok(otlp::encode_response(None)),
        Ok(upstream) => Err(grpc_status_for_upstream(upstream.status)),
        Err(refusal) => Err(grpc_status_for_refusal(&refusal)),
    }
}

fn is_success(http_status: u16) -> bool {
    http_status / 100 == 2
}

fn handle_http(app: &App, request: &Request) -> Response {
    let signal = match (request.method.as_str(), request.path()) {
        ("POST", "/v1/traces") => Signal::Traces,
        ("POST", "/v1/logs") => Signal::Logs,
        ("POST", "/v1/metrics") => Signal::Metrics,
        ("GET", "/healthz") | ("GET", "/readyz") => return Response::text(200, "ok"),
        (_, "/v1/traces") | (_, "/v1/logs") | (_, "/v1/metrics") => return Response::text(405, "use POST"),
        _ => return Response::text(404, "not found"),
    };
    let content_type = request.headers.get("Content-Type").unwrap_or("");
    let is_json = content_type.starts_with("application/json");
    if !is_json && !content_type.starts_with("application/x-protobuf") {
        return Response::text(415, "qedact accepts OTLP/HTTP as protobuf or JSON");
    }
    let body = match request.headers.get("Content-Encoding").map(|encoding| encoding.trim()) {
        None | Some("") | Some("identity") => request.body.clone(),
        Some("gzip") => match gzip::decompress(&request.body, app.max_body) {
            Ok(inflated) => inflated,
            Err(gzip::Error::TooLarge) => return Response::text(413, "body too large"),
            Err(gzip::Error::Invalid) => return Response::text(400, "bad gzip"),
        },
        Some(other) => return Response::text(415, &format!("unsupported Content-Encoding {other}")),
    };
    let protobuf = if is_json {
        match otlp::json::decode(signal, &body) {
            Ok(protobuf) => protobuf,
            Err(error) => {
                let reason = why_not_otlp(error);
                log::warn("refused a request that isn't OTLP/JSON", &[("signal", Field::Text(signal.name())), ("reason", Field::Text(reason))]);
                return Response::text(400, &format!("not OTLP/JSON: {reason}"));
            }
        }
    } else {
        body
    };
    match export(app, signal, &protobuf) {
        Ok(upstream) if is_json && is_success(upstream.status) => {
            Response::new(upstream.status, "application/json", otlp::json::encode_response(signal, None).into_bytes())
        }
        Ok(upstream) => pass_back(upstream),
        Err(refusal) => {
            let mut response = Response::text(refusal.http_status, &refusal.reason);
            if refusal.http_status == 503 {
                response.headers.add("Retry-After", RETRY_AFTER_SECONDS_WHEN_UPSTREAM_IS_DOWN);
            }
            response
        }
    }
}

fn why_not_otlp(error: otlp::Error) -> &'static str {
    match error {
        otlp::Error::Malformed(reason) => reason,
        otlp::Error::TooDeep => "values nested too deeply",
    }
}

fn export(app: &App, signal: Signal, body: &[u8]) -> Result<Response, Refusal> {
    let redacted = match redaction::redact_request(&app.policy, &app.detector, signal, body, app.mode) {
        Ok(redacted) => redacted,
        Err(RedactionError::NotOtlp(error)) => {
            let reason = why_not_otlp(error);
            log::warn("refused a request that isn't OTLP", &[("signal", Field::Text(signal.name())), ("reason", Field::Text(reason))]);
            return Err(refusal(400, &format!("not OTLP: {reason}")));
        }
        Err(RedactionError::SecondWalkFailed) => return Err(refusal(500, "the second walk failed")),
    };
    let upstream = match forward(app, signal, &redacted.body) {
        Ok(upstream) => upstream,
        Err(error) => {
            log::error("forwarding failed", &[("signal", Field::Text(signal.name())), ("error", Field::Text(&error))]);
            return Err(refusal(503, "the next hop is unavailable"));
        }
    };
    let stats = &redacted.stats;
    let redactions: u64 = redacted.findings.values().map(|finding| finding.count).sum();
    log::info(
        "request",
        &[
            ("signal", Field::Text(signal.name())),
            ("texts", Field::Number((stats.cached + stats.analyzed) as u64)),
            ("analyzed", Field::Number(stats.analyzed as u64)),
            ("cached", Field::Number(stats.cached as u64)),
            ("detect_ms", Field::Number(stats.elapsed.as_millis() as u64)),
            ("redactions", Field::Number(redactions)),
            ("upstream", Field::Number(upstream.status as u64)),
        ],
    );
    if is_success(upstream.status) && !redacted.findings.is_empty() {
        report(app, &redacted.findings);
    }
    Ok(upstream)
}

fn forward(app: &App, signal: Signal, body: &[u8]) -> Result<Response, String> {
    let mut headers = app.upstream_headers.clone();
    headers.add("Content-Type", "application/x-protobuf");
    headers.add("Content-Encoding", "gzip");
    let compressed = gzip::compress(body, GZIP_LEVEL_FOR_UPSTREAM);
    let path = format!("{}/v1/{}", app.upstream_base_path, signal.name());
    app.upstream.send("POST", &path, &headers, &compressed).map_err(|error| error.to_string())
}

fn pass_back(upstream: Response) -> Response {
    let content_type = upstream.headers.get("Content-Type").unwrap_or("").to_string();
    let mut response = Response::new(upstream.status, &content_type, upstream.body.clone());
    if let Some(retry_after) = upstream.headers.get("Retry-After") {
        response.headers.add("Retry-After", retry_after);
    }
    response
}

fn report(app: &App, findings: &Findings) {
    let verb = match app.mode {
        Mode::Redact => "redacted",
        Mode::Flag => "found",
    };
    for (key, finding) in findings {
        log::warn(
            verb,
            &[
                ("finding", Field::Flag(true)),
                ("entity", Field::Text(&key.entity)),
                ("field", Field::Text(&key.field)),
                ("detector", Field::Text(&key.detector)),
                ("service", Field::Text(&key.service)),
                ("code", Field::Text(&key.redacted_code_location)),
                ("count", Field::Number(finding.count)),
                ("trace_id", Field::Text(&finding.first_trace_id)),
            ],
        );
    }
    if !app.sends_finding_logs {
        return;
    }
    let request = findings::export_request(findings, &app.instance, log::now_nanos(), app.mode);
    match forward(app, Signal::Logs, &request) {
        Ok(response) if is_success(response.status) => {}
        Ok(response) => log::error("sending findings failed", &[("status", Field::Number(response.status as u64))]),
        Err(error) => log::error("sending findings failed", &[("error", Field::Text(&error))]),
    }
}
