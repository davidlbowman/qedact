//! qedact: finds and redacts PHI and PII in OpenTelemetry data, and flags where it came from.
//!
//! It receives OTLP/HTTP protobuf, from a Collector, and forwards each request redacted to the
//! next hop. Every string is scanned by Presidio's analyzer, and values under sensitive keys are
//! redacted whole. Each redaction is reported as a finding: a log record of the service `qedact`
//! that says what kind of identifier was found, in which field, service and trace.
//!
//! It fails closed. When Presidio can't be reached it answers 503, which the Collector retries,
//! and never forwards what it couldn't scan.

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use clap::Parser;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use prost::Message;
use tracing::{error, info, warn};

mod depth;
mod detect;
mod json;
mod otlp;
mod policy;
mod redact;

use detect::Detector;
use policy::Policy;

/// The deepest nesting of messages qedact decodes. OTLP itself is six deep down to a span's
/// attribute; each level of a nested map or array adds three.
pub const MAX_DEPTH: usize = 512;

#[derive(Parser)]
#[command(about = "Find and redact PHI and PII in OTLP/HTTP telemetry")]
struct Args {
    /// Address to listen on for OTLP/HTTP.
    #[arg(long, env = "QEDACT_LISTEN", default_value = "0.0.0.0:4318")]
    listen: String,
    /// Base URL of the next hop's OTLP/HTTP receiver.
    #[arg(long, env = "QEDACT_UPSTREAM")]
    upstream: String,
    /// Headers for the next hop, as `name=value,name=value`: for an API key, say.
    #[arg(long, env = "QEDACT_UPSTREAM_HEADERS", default_value = "")]
    upstream_headers: String,
    /// Base URL of Presidio's analyzer.
    #[arg(long, env = "QEDACT_PRESIDIO", default_value = "http://localhost:3000")]
    presidio: String,
    /// The policy file.
    #[arg(long, env = "QEDACT_POLICY", default_value = "/etc/qedact/qedact.toml")]
    policy: String,
    /// Texts per call to Presidio.
    #[arg(long, env = "QEDACT_BATCH", default_value_t = 64)]
    batch: usize,
    /// Distinct texts whose detections are remembered.
    #[arg(long, env = "QEDACT_CACHE", default_value_t = 100_000)]
    cache: usize,
    /// Seconds to wait for Presidio, and for the next hop.
    #[arg(long, env = "QEDACT_TIMEOUT", default_value_t = 30)]
    timeout: u64,
    /// The largest request body, in MiB, after decompression.
    #[arg(long, env = "QEDACT_MAX_BODY_MIB", default_value_t = 64)]
    max_body_mib: usize,
    /// `redact` replaces what it finds. `flag` only reports it, and forwards the data unchanged:
    /// for trying a policy out before enforcing it.
    #[arg(long, env = "QEDACT_MODE", default_value = "redact")]
    mode: Mode,
    /// Don't send findings upstream as logs; only write them to stdout.
    #[arg(long, env = "QEDACT_NO_FINDING_LOGS")]
    no_finding_logs: bool,
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
enum Mode {
    Redact,
    Flag,
}

struct App {
    redact: bool,
    policy: Policy,
    detector: Detector,
    client: reqwest::Client,
    upstream: String,
    headers: HeaderMap,
    presidio: String,
    max_body: usize,
    finding_logs: bool,
    instance: String,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let policy = std::fs::read_to_string(&args.policy)
        .map_err(|e| format!("{}: {e}", args.policy))
        .and_then(|text| Policy::parse(&text).map_err(|e| format!("{}: {e}", args.policy)))
        .unwrap_or_else(|e| {
            error!("policy: {e}");
            std::process::exit(2)
        });
    let headers = parse_headers(&args.upstream_headers).unwrap_or_else(|e| {
        error!("upstream headers: {e}");
        std::process::exit(2)
    });
    let timeout = Duration::from_secs(args.timeout);
    let app = Arc::new(App {
        redact: args.mode == Mode::Redact,
        policy,
        detector: Detector::new(&args.presidio, timeout, args.cache, args.batch),
        client: reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .expect("an HTTP client"),
        upstream: args.upstream.trim_end_matches('/').to_owned(),
        headers,
        presidio: args.presidio.trim_end_matches('/').to_owned(),
        max_body: args.max_body_mib << 20,
        finding_logs: !args.no_finding_logs,
        instance: std::env::var("HOSTNAME").unwrap_or_else(|_| "qedact".into()),
    });

    let router = Router::new()
        .route("/v1/traces", post(traces))
        .route("/v1/logs", post(logs))
        .route("/v1/metrics", post(metrics))
        .route("/healthz", get(|| async { "ok" }))
        .route("/readyz", get(ready))
        .layer(DefaultBodyLimit::max(app.max_body))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(&args.listen)
        .await
        .unwrap_or_else(|e| {
            error!("listen on {}: {e}", args.listen);
            std::process::exit(2)
        });
    if args.mode == Mode::Flag {
        warn!("flag mode: findings are reported, and the data is forwarded UNREDACTED");
    }
    info!(listen = %args.listen, upstream = %args.upstream, "qedact is up");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("serve");
}

async fn traces(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    handle::<ExportTraceServiceRequest>(&app, &headers, &body, "traces", otlp::traces).await
}

async fn logs(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    handle::<ExportLogsServiceRequest>(&app, &headers, &body, "logs", otlp::logs).await
}

async fn metrics(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    handle::<ExportMetricsServiceRequest>(&app, &headers, &body, "metrics", otlp::metrics).await
}

/// Ready when Presidio is.
async fn ready(State(app): State<Arc<App>>) -> Response {
    match app
        .client
        .get(format!("{}/health", app.presidio))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => "ok".into_response(),
        Ok(r) => (
            StatusCode::SERVICE_UNAVAILABLE,
            format!("Presidio: {}", r.status()),
        )
            .into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, format!("Presidio: {e}")).into_response(),
    }
}

type Walk<M> = fn(&mut M, &Policy, &mut dyn otlp::Visitor);

async fn handle<M: Message + Default>(
    app: &App,
    headers: &HeaderMap,
    body: &[u8],
    signal: &'static str,
    walk: Walk<M>,
) -> Response {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("application/x-protobuf") {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "qedact accepts OTLP/HTTP protobuf only",
        )
            .into_response();
    }
    let body = match decompress(headers, body, app.max_body) {
        Ok(b) => b,
        Err((status, e)) => return (status, e).into_response(),
    };
    if depth::exceeds(&body, MAX_DEPTH) {
        warn!(signal, "request nests deeper than {MAX_DEPTH}, refused");
        return (StatusCode::BAD_REQUEST, "nested too deeply").into_response();
    }
    let mut request = match M::decode(&body[..]) {
        Ok(r) => r,
        Err(e) => {
            warn!(signal, "undecodable request: {e}");
            return (StatusCode::BAD_REQUEST, format!("not OTLP: {e}")).into_response();
        }
    };

    let mut collect = redact::Collect::new(&app.policy);
    walk(&mut request, &app.policy, &mut collect);
    let (hits, stats) = match app.detector.analyze(&collect.texts, &app.policy).await {
        Ok(found) => found,
        Err(e) => {
            // Fail closed: the Collector keeps the data and retries.
            error!(signal, "detection failed, nothing forwarded: {e}");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, "5")],
                "PHI detection is unavailable",
            )
                .into_response();
        }
    };
    let mut apply = redact::Apply::new(&app.policy, collect.texts, hits, app.redact);
    walk(&mut request, &app.policy, &mut apply);

    let response = match forward(app, signal, &request.encode_to_vec()).await {
        Ok(r) => r,
        Err(e) => {
            error!(signal, "forwarding failed: {e}");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, "5")],
                "the next hop is unavailable",
            )
                .into_response();
        }
    };
    let status = response.status();
    let redactions: u64 = apply.findings.values().map(|f| f.count).sum();
    info!(
        signal,
        texts = stats.cached + stats.analyzed,
        analyzed = stats.analyzed,
        cached = stats.cached,
        presidio_ms = stats.elapsed.as_millis() as u64,
        redactions,
        upstream = status.as_u16(),
        "request"
    );
    // Findings are reported only once the data is accepted, so a retry doesn't repeat them.
    if status.is_success() && !apply.findings.is_empty() {
        report(app, &apply.findings).await;
    }
    pass_back(response).await
}

/// The body, gunzipped if it came compressed, refused past `max` bytes.
fn decompress(
    headers: &HeaderMap,
    body: &[u8],
    max: usize,
) -> Result<Vec<u8>, (StatusCode, String)> {
    let encoding = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("identity");
    match encoding {
        "identity" | "" => Ok(body.to_vec()),
        "gzip" => {
            let mut out = Vec::new();
            GzDecoder::new(body)
                .take(max as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("bad gzip: {e}")))?;
            if out.len() > max {
                return Err((StatusCode::PAYLOAD_TOO_LARGE, "body too large".into()));
            }
            Ok(out)
        }
        other => Err((
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("unsupported Content-Encoding {other}"),
        )),
    }
}

async fn forward(app: &App, signal: &str, body: &[u8]) -> Result<reqwest::Response, String> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    std::io::Write::write_all(&mut gz, body).map_err(|e| e.to_string())?;
    let compressed = gz.finish().map_err(|e| e.to_string())?;
    app.client
        .post(format!("{}/v1/{signal}", app.upstream))
        .headers(app.headers.clone())
        .header(header::CONTENT_TYPE, "application/x-protobuf")
        .header(header::CONTENT_ENCODING, "gzip")
        .body(compressed)
        .send()
        .await
        .map_err(|e| e.to_string())
}

/// The next hop's answer, passed back as it came, so partial successes reach the Collector.
async fn pass_back(response: reqwest::Response) -> Response {
    let status = response.status();
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let retry_after = response.headers().get(header::RETRY_AFTER).cloned();
    let body = response.bytes().await.unwrap_or_default();
    let mut out = (status, body).into_response();
    if let Some(v) = content_type {
        out.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    if let Some(v) = retry_after {
        out.headers_mut().insert(header::RETRY_AFTER, v);
    }
    out
}

/// Writes each finding to stdout, and sends them upstream as logs.
async fn report(app: &App, findings: &std::collections::BTreeMap<redact::Where, redact::Finding>) {
    for (at, f) in findings {
        warn!(
            finding = true,
            entity = %at.entity,
            field = %at.field,
            detector = %at.detector,
            service = %at.service,
            count = f.count,
            trace_id = %hex(&f.trace_id),
            "{}",
            if app.redact { "redacted" } else { "found" }
        );
    }
    if !app.finding_logs {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let request = redact::findings_request(findings, &app.instance, now, app.redact);
    match forward(app, "logs", &request.encode_to_vec()).await {
        Ok(r) if r.status().is_success() => {}
        Ok(r) => error!("sending findings: upstream answered {}", r.status()),
        Err(e) => error!("sending findings: {e}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_headers(spec: &str) -> Result<HeaderMap, String> {
    let mut out = HeaderMap::new();
    for pair in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("{pair:?} isn't name=value"))?;
        out.insert(
            HeaderName::try_from(name.trim()).map_err(|e| format!("{name}: {e}"))?,
            HeaderValue::try_from(value.trim()).map_err(|e| format!("{name}: {e}"))?,
        );
    }
    Ok(out)
}
