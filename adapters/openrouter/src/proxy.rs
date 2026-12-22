use std::time::Instant;

use findings::Findings;
use http::{Headers, Request, Responder, Response};
use json::Value;
use prompt_redaction::chat::{self, Caller, ChatError, ChatRedaction, Inspection, SIGNAL};
use prompt_redaction::response::{restore_body, SseRestorer};
use prompt_redaction::restore::Restoration;
use service::{Service, TelemetrySink};
use telemetry::log::{self, Field};

use crate::metrics::{PROMPT_INSPECTION_DURATION, PROMPT_REQUESTS};
use crate::OpenRouterAdapter;

const CHAT_PATHS: [&str; 2] = ["/api/v1/chat/completions", "/v1/chat/completions"];
const MODELS_PATHS: [&str; 2] = ["/api/v1/models", "/v1/models"];
const FORWARDED_HEADERS: [&str; 3] = ["Authorization", "X-Title", "Accept"];
const UNNAMED_APP: &str = "unnamed-app";
const LONGEST_APP_NAME: usize = 100;
const JSON: &str = "application/json";
const EVENT_STREAM: &str = "text/event-stream";

struct Outcome {
    name: &'static str,
    upstream_status: u16,
    streamed: bool,
}

fn outcome(name: &'static str) -> Outcome {
    Outcome { name, upstream_status: 0, streamed: false }
}

pub fn error_response(status: u16, message: &str, metadata: Option<Value>) -> Response {
    let mut error = vec![("code".to_string(), Value::Number(status.to_string())), ("message".to_string(), Value::String(message.to_string()))];
    if let Some(metadata) = metadata {
        error.push(("metadata".to_string(), metadata));
    }
    let body = Value::Object(vec![("error".to_string(), Value::Object(error))]);
    Response::new(status, JSON, json::to_string(&body).into_bytes())
}

fn blocked_response(entities: &[String]) -> Response {
    let message = format!("qedact blocked this request because it contains {}. Remove it and send the request again.", entities.join(", "));
    let listed = Value::Array(entities.iter().map(|entity| Value::String(entity.clone())).collect());
    let metadata = Value::Object(vec![("qedact".to_string(), Value::Object(vec![("blocked_entities".to_string(), listed)]))]);
    error_response(403, &message, Some(metadata))
}

fn printable(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).take(LONGEST_APP_NAME).collect::<String>().trim().to_string()
}

pub fn calling_app(headers: &Headers) -> String {
    if let Some(title) = headers.get("X-Title").map(printable).filter(|title| !title.is_empty()) {
        return title;
    }
    let referer_host = headers.get("HTTP-Referer").map(|referer| {
        let without_scheme = referer.split_once("://").map_or(referer, |(_, rest)| rest);
        printable(without_scheme.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or(""))
    });
    referer_host.filter(|host| !host.is_empty()).unwrap_or_else(|| UNNAMED_APP.to_string())
}

pub fn origin_of(referer: &str) -> Option<String> {
    let (scheme, rest) = referer.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    if !["http", "https"].contains(&scheme) || host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

fn upstream_headers(request: &Request) -> Headers {
    let mut headers = Headers::new();
    for name in FORWARDED_HEADERS {
        if let Some(value) = request.headers.get(name) {
            headers.add(name, value);
        }
    }
    if let Some(origin) = request.headers.get("HTTP-Referer").and_then(origin_of) {
        headers.add("HTTP-Referer", &origin);
    }
    headers.add("Content-Type", JSON);
    headers.add("Accept-Encoding", "identity");
    headers
}

fn upstream_path(adapter: &OpenRouterAdapter, endpoint: &str) -> String {
    format!("{}{endpoint}", adapter.settings.upstream.path.trim_end_matches('/'))
}

fn draining_response() -> Response {
    let mut response = error_response(503, "qedact is shutting down", None);
    response.headers.add("Connection", "close");
    response
}

pub fn handle(adapter: &OpenRouterAdapter, service: &Service, sink: &dyn TelemetrySink, request: &Request, responder: &mut Responder) -> Option<Response> {
    let path = request.path();
    if CHAT_PATHS.contains(&path) {
        if request.method != "POST" {
            return Some(error_response(405, "use POST", None));
        }
        return proxy_chat(adapter, service, sink, request, responder);
    }
    if MODELS_PATHS.contains(&path) && request.method == "GET" {
        return Some(forward_models(adapter, request));
    }
    if request.method == "GET" {
        if let Some(answer) = service.answer_health(path) {
            return Some(answer);
        }
    }
    Some(error_response(404, "qedact's prompt adapter serves /api/v1/chat/completions", None))
}

fn forward_models(adapter: &OpenRouterAdapter, request: &Request) -> Response {
    match adapter.settings.client.send("GET", &upstream_path(adapter, "/models"), &upstream_headers(request), b"") {
        Ok(upstream) => pass_back(upstream.status, &upstream.headers, upstream.body),
        Err(_) => error_response(502, "the upstream provider is unreachable", None),
    }
}

fn pass_back(status: u16, headers: &Headers, body: Vec<u8>) -> Response {
    let mut response = Response::new(status, headers.get("Content-Type").unwrap_or(JSON), body);
    if let Some(retry_after) = headers.get("Retry-After") {
        response.headers.add("Retry-After", retry_after);
    }
    response
}

fn inspect(adapter: &OpenRouterAdapter, service: &Service, request: &Request, app: &str) -> Result<ChatRedaction, ChatError> {
    service.detection.inspect_prompts(|policy, detector, rules| {
        let inspection = Inspection {
            policy,
            detector,
            rules,
            mode: service.mode,
            key: &adapter.settings.stand_in_key,
            caller: Caller { app, instance: &service.instance },
        };
        chat::redact_chat(&request.body, &inspection)
    })
}

fn proxy_chat(adapter: &OpenRouterAdapter, service: &Service, sink: &dyn TelemetrySink, request: &Request, responder: &mut Responder) -> Option<Response> {
    let started = Instant::now();
    let app = calling_app(&request.headers);
    if service.lifecycle.is_draining() {
        record_request(service, &app, &outcome("draining"));
        return Some(draining_response());
    }
    let _in_flight = service.lifecycle.track_request();
    let redaction = match inspect(adapter, service, request, &app) {
        Ok(redaction) => redaction,
        Err(error) => {
            let reason = match error {
                ChatError::NotJson => "the body isn't JSON",
                ChatError::NotAChatRequest(reason) => reason,
            };
            record_request(service, &app, &outcome("invalid"));
            return Some(error_response(400, &format!("not a chat completions request: {reason}"), None));
        }
    };
    service.metrics.record_duration(&PROMPT_INSPECTION_DURATION, &[], started.elapsed());
    service.record_detection(SIGNAL, &redaction.findings, &redaction.stats);
    if !redaction.blocked.is_empty() {
        finish(service, sink, &app, &redaction, &outcome("blocked"));
        return Some(blocked_response(&redaction.blocked));
    }
    let headers = upstream_headers(request);
    let path = upstream_path(adapter, "/chat/completions");
    let (answer, result) = if redaction.streams {
        stream_upstream(adapter, &path, &headers, &redaction, responder)
    } else {
        whole_upstream(adapter, &path, &headers, &redaction)
    };
    finish(service, sink, &app, &redaction, &result);
    answer
}

fn upstream_outcome(status: u16, streamed: bool) -> Outcome {
    let name = if (200..300).contains(&status) { "forwarded" } else { "upstream_rejected" };
    Outcome { name, upstream_status: status, streamed }
}

fn unreachable() -> (Option<Response>, Outcome) {
    (Some(error_response(502, "the upstream provider is unreachable", None)), outcome("upstream_unavailable"))
}

fn whole_upstream(adapter: &OpenRouterAdapter, path: &str, headers: &Headers, redaction: &ChatRedaction) -> (Option<Response>, Outcome) {
    match adapter.settings.client.send("POST", path, headers, &redaction.body) {
        Ok(upstream) => {
            let body = restore_body(&upstream.body, &redaction.restoration);
            (Some(pass_back(upstream.status, &upstream.headers, body)), upstream_outcome(upstream.status, false))
        }
        Err(_) => unreachable(),
    }
}

fn stream_upstream(adapter: &OpenRouterAdapter, path: &str, headers: &Headers, redaction: &ChatRedaction, responder: &mut Responder) -> (Option<Response>, Outcome) {
    let mut upstream = match adapter.settings.client.open("POST", path, headers, &redaction.body) {
        Ok(upstream) => upstream,
        Err(_) => return unreachable(),
    };
    let is_event_stream = upstream.headers.get("Content-Type").is_some_and(|content_type| content_type.starts_with(EVENT_STREAM));
    if upstream.status != 200 || !is_event_stream {
        let body = match upstream.body.read_to_end(adapter.settings.max_body) {
            Ok(body) => body,
            Err(_) => return unreachable(),
        };
        let restored = restore_body(&body, &redaction.restoration);
        return (Some(pass_back(upstream.status, &upstream.headers, restored)), upstream_outcome(upstream.status, false));
    }
    let mut client_headers = Headers::new();
    client_headers.add("Content-Type", EVENT_STREAM);
    client_headers.add("Cache-Control", "no-cache");
    if responder.start(200, &client_headers).is_err() {
        return (None, outcome("client_gone"));
    }
    let relayed = relay_events(&mut upstream.body, &redaction.restoration, responder);
    let result = if relayed { upstream_outcome(200, true) } else { Outcome { name: "stream_broken", upstream_status: 200, streamed: true } };
    (None, result)
}

fn relay_events(body: &mut http::BodyStream, restoration: &Restoration, responder: &mut Responder) -> bool {
    let mut restorer = SseRestorer::new(restoration);
    loop {
        match body.next_piece() {
            Ok(Some(piece)) => {
                if responder.send(&restorer.push(&piece)).is_err() {
                    return false;
                }
            }
            Ok(None) => return responder.send(&restorer.finish()).is_ok(),
            Err(_) => {
                let _ = responder.send(&restorer.finish());
                return false;
            }
        }
    }
}

fn record_request(service: &Service, app: &str, result: &Outcome) {
    service.metrics.add(&PROMPT_REQUESTS, &[("outcome", result.name), ("app", app)], 1.0);
}

fn finish(service: &Service, sink: &dyn TelemetrySink, app: &str, redaction: &ChatRedaction, result: &Outcome) {
    record_request(service, app, result);
    report_findings(service, sink, &redaction.findings);
    let stats = &redaction.stats;
    log::info(
        "prompt request",
        &[
            ("app", Field::Text(app)),
            ("outcome", Field::Text(result.name)),
            ("texts", Field::Number((stats.cached + stats.analyzed) as u64)),
            ("analyzed", Field::Number(stats.analyzed as u64)),
            ("detect_ms", Field::Number(stats.elapsed.as_millis() as u64)),
            ("stand_ins", Field::Number(findings::values_redacted(&redaction.findings))),
            ("upstream", Field::Number(result.upstream_status as u64)),
            ("streamed", Field::Flag(result.streamed)),
        ],
    );
}

fn report_findings(service: &Service, sink: &dyn TelemetrySink, findings: &Findings) {
    if !findings.is_empty() {
        service.report(findings, sink);
    }
}
