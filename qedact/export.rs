use http::{Request, Response};
use otlp::Signal;
use redaction::{FindingKey, Findings, Mode, Redaction, RedactionError};

use crate::delivery::Handoff;
use crate::findings;
use crate::log::{self, Field};
use crate::owners::Owner;
use crate::metrics::{
    DETECTION_DURATION, DETECTOR_CACHE_HITS, DETECTOR_GATE_SKIPS, DETECTOR_MODEL_READS, DETECTOR_TEMPLATE_REUSES, DETECTOR_TEXTS, FINDINGS, REDACTIONS, REQUESTS,
    REQUEST_SIZE, SLOT_INFERRED, STRICT_REDACTED,
};
use crate::upstream::is_success;
use crate::App;

const RETRY_AFTER_SECONDS: &str = "5";
const PROMETHEUS_TEXT_FORMAT: &str = "text/plain; version=0.0.4; charset=utf-8";
const ACCEPTED: &str = "accepted";

#[derive(Clone, Copy)]
pub enum Protocol {
    Http,
    Grpc,
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Protocol::Http => "http",
            Protocol::Grpc => "grpc",
        }
    }
}

enum Accepted {
    Forwarded(Response),
    Queued,
}

struct Refusal {
    http_status: u16,
    outcome: &'static str,
    reason: String,
}

fn refusal(http_status: u16, outcome: &'static str, reason: &str) -> Refusal {
    Refusal { http_status, outcome, reason: reason.to_string() }
}

fn draining() -> Refusal {
    refusal(503, "draining", "qedact is shutting down")
}

fn health_answer(app: &App, path: &str) -> Option<Response> {
    match path {
        "/healthz" => Some(Response::text(200, "ok")),
        "/readyz" if app.lifecycle.is_draining() => Some(Response::text(503, "draining")),
        "/readyz" => Some(Response::text(200, "ok")),
        _ => None,
    }
}

pub fn answer_health_listener(app: &App, request: &Request) -> Response {
    if let Some(answer) = health_answer(app, request.path()) {
        return answer;
    }
    match request.path() {
        "/metrics" => Response::new(200, PROMETHEUS_TEXT_FORMAT, app.metrics.prometheus_text().into_bytes()),
        _ => Response::text(404, "health checks and metrics only"),
    }
}

fn record_request(app: &App, signal: Signal, protocol: Protocol, outcome: &str) {
    app.metrics.add(&REQUESTS, &[("signal", signal.name()), ("protocol", protocol.name()), ("outcome", outcome)], 1.0);
}

pub fn handle_http(app: &App, request: &Request) -> Response {
    let signal = match (request.method.as_str(), request.path()) {
        ("POST", "/v1/traces") => Signal::Traces,
        ("POST", "/v1/logs") => Signal::Logs,
        ("POST", "/v1/metrics") => Signal::Metrics,
        (_, "/v1/traces") | (_, "/v1/logs") | (_, "/v1/metrics") => return Response::text(405, "use POST"),
        ("GET", path) => return health_answer(app, path).unwrap_or_else(|| Response::text(404, "not found")),
        _ => return Response::text(404, "not found"),
    };
    let _in_flight = app.lifecycle.track_request();
    let (response, outcome) = match export_http(app, signal, request) {
        Ok(response) if is_success(response.status) => (response, ACCEPTED),
        Ok(response) => (response, "upstream_rejected"),
        Err(refusal) => (refusal_response(app, &refusal), refusal.outcome),
    };
    record_request(app, signal, Protocol::Http, outcome);
    response
}

fn refusal_response(app: &App, refusal: &Refusal) -> Response {
    let mut response = Response::text(refusal.http_status, &refusal.reason);
    if refusal.http_status == 503 {
        response.headers.add("Retry-After", RETRY_AFTER_SECONDS);
    }
    if app.lifecycle.is_draining() {
        response.headers.add("Connection", "close");
    }
    response
}

fn export_http(app: &App, signal: Signal, request: &Request) -> Result<Response, Refusal> {
    let content_type = request.headers.get("Content-Type").unwrap_or("");
    let is_json = content_type.starts_with("application/json");
    if !is_json && !content_type.starts_with("application/x-protobuf") {
        return Err(refusal(415, "invalid", "qedact accepts OTLP/HTTP as protobuf or JSON"));
    }
    let body = match request.headers.get("Content-Encoding").map(str::trim) {
        None | Some("") | Some("identity") => request.body.clone(),
        Some("gzip") => match gzip::decompress(&request.body, app.max_body) {
            Ok(inflated) => inflated,
            Err(gzip::Error::TooLarge) => return Err(refusal(413, "too_large", "body too large")),
            Err(gzip::Error::Invalid) => return Err(refusal(400, "invalid", "bad gzip")),
        },
        Some(other) => return Err(refusal(415, "invalid", &format!("unsupported Content-Encoding {other}"))),
    };
    let protobuf = if is_json {
        otlp::json::decode(signal, &body).map_err(|error| {
            let reason = why_not_otlp(error);
            log::warn("refused a request that isn't OTLP/JSON", &[("signal", Field::Text(signal.name())), ("reason", Field::Text(reason))]);
            refusal(400, "invalid", &format!("not OTLP/JSON: {reason}"))
        })?
    } else {
        body
    };
    let success = || {
        if is_json {
            Response::new(200, "application/json", otlp::json::encode_response(signal, None).into_bytes())
        } else {
            Response::new(200, "application/x-protobuf", otlp::encode_response(None))
        }
    };
    match export(app, signal, Protocol::Http, &protobuf)? {
        Accepted::Queued => Ok(success()),
        Accepted::Forwarded(upstream) if is_json && is_success(upstream.status) => Ok(success()),
        Accepted::Forwarded(upstream) => Ok(pass_back(upstream)),
    }
}

pub fn export_grpc(app: &App, call: &grpc::Call) -> Result<Vec<u8>, grpc::Status> {
    let signal = match call.path.as_str() {
        grpc::OTLP_TRACES => Signal::Traces,
        grpc::OTLP_LOGS => Signal::Logs,
        _ => Signal::Metrics,
    };
    let _in_flight = app.lifecycle.track_request();
    let (answer, outcome) = match export(app, signal, Protocol::Grpc, &call.message) {
        Ok(Accepted::Queued) => (Ok(otlp::encode_response(None)), ACCEPTED),
        Ok(Accepted::Forwarded(upstream)) if is_success(upstream.status) => (Ok(otlp::encode_response(None)), ACCEPTED),
        Ok(Accepted::Forwarded(upstream)) => (Err(grpc_status_for_upstream(upstream.status)), "upstream_rejected"),
        Err(refusal) => (Err(grpc_status_for_refusal(&refusal)), refusal.outcome),
    };
    record_request(app, signal, Protocol::Grpc, outcome);
    answer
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

fn why_not_otlp(error: otlp::Error) -> &'static str {
    match error {
        otlp::Error::Malformed(reason) => reason,
        otlp::Error::TooDeep => "values nested too deeply",
    }
}

fn export(app: &App, signal: Signal, protocol: Protocol, body: &[u8]) -> Result<Accepted, Refusal> {
    if app.lifecycle.is_draining() {
        return Err(draining());
    }
    app.metrics.add(&REQUEST_SIZE, &[("signal", signal.name()), ("protocol", protocol.name())], body.len() as f64);
    let redacted = match app.detection.redact(signal, body, app.mode) {
        Ok(redacted) => redacted,
        Err(RedactionError::NotOtlp(error)) => {
            let reason = why_not_otlp(error);
            log::warn("refused a request that isn't OTLP", &[("signal", Field::Text(signal.name())), ("reason", Field::Text(reason))]);
            return Err(refusal(400, "invalid", &format!("not OTLP: {reason}")));
        }
        Err(RedactionError::SecondWalkFailed) => return Err(refusal(500, "failed", "the second walk failed")),
    };
    record_detection(app, signal, &redacted);
    let accepted = match app.delivery.hand_off(signal, &redacted.body, &app.metrics) {
        Handoff::Forwarded(upstream) => Accepted::Forwarded(upstream),
        Handoff::Queued => Accepted::Queued,
        Handoff::QueueFull => {
            log::warn("the sending queue is full; refused a request", &[("signal", Field::Text(signal.name()))]);
            return Err(refusal(503, "queue_full", "qedact's sending queue is full"));
        }
        Handoff::NotStored => return Err(refusal(503, "queue_unavailable", "qedact couldn't store the request in its queue")),
        Handoff::Unreachable(error) => {
            log::error("forwarding failed", &[("signal", Field::Text(signal.name())), ("error", Field::Text(&error))]);
            return Err(refusal(503, "upstream_unavailable", "the next hop is unavailable"));
        }
    };
    log_request(signal, &redacted, &accepted);
    let delivered_or_queued = match &accepted {
        Accepted::Forwarded(upstream) => is_success(upstream.status),
        Accepted::Queued => true,
    };
    if delivered_or_queued && !redacted.findings.is_empty() {
        report(app, &redacted.findings);
    }
    Ok(accepted)
}

fn owner_of(app: &App, key: &FindingKey) -> Option<Owner> {
    app.detection.owner_of(&key.service, &key.redacted_code_location)
}

fn values_found(findings: &Findings) -> u64 {
    findings.values().map(|finding| finding.count).sum()
}

fn record_detection(app: &App, signal: Signal, redacted: &Redaction) {
    let metrics = &app.metrics;
    let stats = &redacted.stats;
    metrics.record_duration(&DETECTION_DURATION, &[("signal", signal.name())], stats.elapsed);
    metrics.add(&DETECTOR_TEXTS, &[], (stats.cached + stats.analyzed) as f64);
    metrics.add(&DETECTOR_CACHE_HITS, &[], stats.cached as f64);
    metrics.add(&DETECTOR_MODEL_READS, &[], stats.read_by_models as f64);
    metrics.add(&DETECTOR_TEMPLATE_REUSES, &[], stats.reused_from_template as f64);
    metrics.add(&DETECTOR_GATE_SKIPS, &[], stats.skipped_by_gate as f64);
    metrics.add(&SLOT_INFERRED, &[], stats.inferred_from_slots as f64);
    metrics.add(&STRICT_REDACTED, &[], stats.redacted_by_strict as f64);
    for (key, finding) in &redacted.findings {
        let team = owner_of(app, key).map(|owner| owner.team).unwrap_or_default();
        metrics.add(&FINDINGS, &[("entity", &key.entity), ("service", &key.service), ("team", &team)], finding.count as f64);
    }
    if app.mode == Mode::Redact {
        metrics.add(&REDACTIONS, &[], values_found(&redacted.findings) as f64);
    }
}

fn log_request(signal: Signal, redacted: &Redaction, accepted: &Accepted) {
    let stats = &redacted.stats;
    let mut fields = vec![
        ("signal", Field::Text(signal.name())),
        ("texts", Field::Number((stats.cached + stats.analyzed) as u64)),
        ("analyzed", Field::Number(stats.analyzed as u64)),
        ("cached", Field::Number(stats.cached as u64)),
        ("detect_ms", Field::Number(stats.elapsed.as_millis() as u64)),
        ("redactions", Field::Number(values_found(&redacted.findings))),
    ];
    match accepted {
        Accepted::Forwarded(upstream) => fields.push(("upstream", Field::Number(upstream.status as u64))),
        Accepted::Queued => fields.push(("queued", Field::Flag(true))),
    }
    log::info("request", &fields);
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
        let team = owner_of(app, key).map(|owner| owner.team).unwrap_or_default();
        log::warn(
            verb,
            &[
                ("finding", Field::Flag(true)),
                ("entity", Field::Text(&key.entity)),
                ("field", Field::Text(&key.field)),
                ("detector", Field::Text(&key.detector)),
                ("service", Field::Text(&key.service)),
                ("code", Field::Text(&key.redacted_code_location)),
                ("team", Field::Text(&team)),
                ("count", Field::Number(finding.count)),
                ("trace_id", Field::Text(&finding.first_trace_id)),
            ],
        );
    }
    if app.sends_finding_logs {
        let request = findings::export_request(findings, &|key| owner_of(app, key), &app.instance, log::now_nanos(), app.mode);
        app.delivery.hand_off_own(Signal::Logs, &request, &app.metrics);
    }
}
