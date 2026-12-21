//! qedact: finds PHI and PII that telemetry carries by accident, redacts it, reports where it
//! came from, and forwards the rest.
//!
//! It takes OTLP/HTTP protobuf on `/v1/traces`, `/v1/logs` and `/v1/metrics`, the way an
//! OpenTelemetry SDK or Collector sends it, and posts the redacted request to the same path
//! upstream. Detection runs in the process: Presidio's pattern recognizers, ported, and two
//! BERT name models. Findings go upstream as logs of the service `qedact`.

mod findings;
mod log;
mod shipped;
mod redact;

use std::time::Duration;

use engine::Detector;
use http::{Client, Headers, Limits, Request, Response, Url};
use log::V;
use otlp::Signal;
use engine::Policy;

const USAGE: &str = "qedact: finds, redacts and reports PHI and PII in OTLP/HTTP telemetry.

Settings, from the environment:
  QEDACT_UPSTREAM          where redacted telemetry goes, as http://host:4318 (required)
  QEDACT_LISTEN            the address to listen on (0.0.0.0:4318)
  QEDACT_POLICY            the policy file (/etc/qedact/qedact.toml)
  QEDACT_MODELS            the folder the policy's model paths are in (/models)
  QEDACT_MODE              redact, or flag to report and forward unchanged (redact)
  QEDACT_UPSTREAM_HEADERS  headers for upstream, as k=v,k=v
  QEDACT_THREADS           connections served at once (16)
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
    // For a container's health check, which has no shell or curl to do it with.
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let port = setting("QEDACT_LISTEN", "0.0.0.0:4318").rsplit(':').next().unwrap_or("4318").to_string();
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
        upstream: Client::new(&url, timeout),
        base: url.path.trim_end_matches('/').to_string(),
        headers,
        max_body: number("QEDACT_MAX_BODY_MIB", 64) << 20,
        finding_logs: std::env::var("QEDACT_NO_FINDING_LOGS").map_or(true, |v| v.is_empty()),
        instance: setting("HOSTNAME", "qedact"),
    };
    let listen = setting("QEDACT_LISTEN", "0.0.0.0:4318");
    if !redact {
        log::warn("flag mode: findings are reported, and the data is forwarded UNREDACTED", &[]);
    }
    log::info("qedact is up", &[("listen", V::S(&listen)), ("upstream", V::S(&upstream))]);
    // Compressed bodies are read whole and then inflated, up to the same limit.
    let limits = Limits { head: 64 * 1024, body: app.max_body };
    let served = http::serve(&listen, number("QEDACT_THREADS", 16), limits, Duration::from_secs(120), |request| handle(&app, request));
    if let Err(e) = served {
        fail(&format!("listen on {listen}: {e}"));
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
    if !content_type.starts_with("application/x-protobuf") {
        return Response::text(415, "qedact accepts OTLP/HTTP protobuf only");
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

    let mut collect = redact::Collect::new(&app.policy);
    if let Err(e) = otlp::rewrite(signal, &body, &mut collect) {
        let reason = match e {
            otlp::Error::Malformed(why) => why,
            otlp::Error::TooDeep => "values nested too deeply",
        };
        log::warn("refused a request that isn't OTLP", &[("signal", V::S(signal.name())), ("reason", V::S(reason))]);
        return Response::text(400, &format!("not OTLP: {reason}"));
    }
    let (hits, stats) = app.detector.analyze(&collect.texts, &app.policy);
    let mut apply = redact::Apply::new(&app.policy, collect.texts, hits, app.redact);
    let Ok(redacted) = otlp::rewrite(signal, &body, &mut apply) else {
        return Response::text(500, "the second walk failed");
    };

    let response = match forward(app, signal, &redacted) {
        Ok(r) => r,
        Err(e) => {
            log::error("forwarding failed", &[("signal", V::S(signal.name())), ("error", V::S(&e))]);
            let mut r = Response::text(503, "the next hop is unavailable");
            r.headers.add("Retry-After", "5");
            return r;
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
    pass_back(response)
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
