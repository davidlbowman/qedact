use std::time::Instant;

use http::{is_success, Headers, Request, Responder, Response};
use prompt_format::{Refusal, ReplyFormat, Route};
use prompt_redaction::request::{redact_request, Caller, Inspection, PromptRedaction, RequestError, SIGNAL};
use prompt_redaction::response::{restore_body, SseRestorer};
use prompt_redaction::restore::Restoration;
use service::outgoing::pass_back;
use service::{Service, TelemetrySink};
use telemetry::log::{self, Field};

use crate::caller::{calling_app, forwarded_headers};
use crate::metrics::{PROMPT_INSPECTION_DURATION, PROMPT_REQUESTS};
use crate::PromptAdapter;

const JSON: &str = "application/json";
const EVENT_STREAM: &str = "text/event-stream";
const UNREACHABLE: &str = "the upstream provider is unreachable";

struct Outcome {
    name: &'static str,
    upstream_status: u16,
    streamed: bool,
}

fn outcome(name: &'static str) -> Outcome {
    Outcome { name, upstream_status: 0, streamed: false }
}

fn refusal_response(adapter: &PromptAdapter, refusal: &Refusal) -> Response {
    let body = (adapter.settings.format.error_body)(refusal);
    Response::new(refusal.status, JSON, json::to_string(&body).into_bytes())
}

fn error_response(adapter: &PromptAdapter, status: u16, message: &str) -> Response {
    refusal_response(adapter, &Refusal { status, message, blocked_entities: &[] })
}

fn blocked_response(adapter: &PromptAdapter, entities: &[String]) -> Response {
    let message = format!("qedact blocked this request because it contains {}. Remove it and send the request again.", entities.join(", "));
    refusal_response(adapter, &Refusal { status: 403, message: &message, blocked_entities: entities })
}

fn upstream_headers(adapter: &PromptAdapter, request: &Request) -> Headers {
    let mut headers = forwarded_headers(&adapter.settings.format.headers, &request.headers);
    headers.add("Content-Type", JSON);
    headers.add("Accept-Encoding", "identity");
    headers
}

fn upstream_path(adapter: &PromptAdapter, route: &Route) -> String {
    format!("{}{}", adapter.settings.upstream_base_path, route.upstream_path)
}

fn draining_response(adapter: &PromptAdapter) -> Response {
    let mut response = error_response(adapter, 503, "qedact is shutting down");
    response.headers.add("Connection", "close");
    response
}

fn route_to<'routes>(routes: &'routes [Route], path: &str) -> Option<&'routes Route> {
    routes.iter().find(|route| route.paths.contains(&path))
}

pub fn answer(adapter: &PromptAdapter, service: &Service, sink: &dyn TelemetrySink, request: &Request, responder: &mut Responder) -> Option<Response> {
    let format = &adapter.settings.format;
    let path = request.path();
    if let Some(route) = route_to(format.scanned_routes, path) {
        if request.method != "POST" {
            return Some(error_response(adapter, 405, "use POST"));
        }
        return proxy_prompt(adapter, service, sink, route, request, responder);
    }
    if request.method == "GET" {
        if let Some(route) = route_to(format.passed_routes, path) {
            return Some(pass_through(adapter, route, request));
        }
        if let Some(answer) = service.answer_health(path) {
            return Some(answer);
        }
    }
    let served = format.scanned_routes.iter().flat_map(|route| route.paths.first()).copied().collect::<Vec<&str>>().join(" and ");
    Some(error_response(adapter, 404, &format!("qedact's prompt adapter serves {served}")))
}

fn pass_through(adapter: &PromptAdapter, route: &Route, request: &Request) -> Response {
    match adapter.settings.upstream.send("GET", &upstream_path(adapter, route), &upstream_headers(adapter, request), b"") {
        Ok(upstream) => pass_back(upstream.status, &upstream.headers, JSON, upstream.body),
        Err(_) => error_response(adapter, 502, UNREACHABLE),
    }
}

fn inspect<'body>(adapter: &PromptAdapter, service: &Service, request: &'body Request, app: &str) -> Result<PromptRedaction<'body>, RequestError> {
    service.detection.inspect_prompts(|policy, detector, rules| {
        let inspection = Inspection {
            format: &adapter.settings.format.request,
            policy,
            detector,
            rules,
            mode: service.mode,
            key: &adapter.settings.stand_in_key,
            caller: Caller { app, instance: &service.instance },
        };
        redact_request(&request.body, &inspection)
    })
}

fn proxy_prompt(adapter: &PromptAdapter, service: &Service, sink: &dyn TelemetrySink, route: &Route, request: &Request, responder: &mut Responder) -> Option<Response> {
    let started = Instant::now();
    let app = calling_app(&adapter.settings.format.headers, &request.headers);
    let _in_flight = service.lifecycle.track_request();
    if service.lifecycle.is_draining() {
        record_request(service, &app, &outcome("draining"));
        return Some(draining_response(adapter));
    }
    let redaction = match inspect(adapter, service, request, &app) {
        Ok(redaction) => redaction,
        Err(error) => {
            let reason = match error {
                RequestError::NotJson => "the body isn't JSON",
                RequestError::Malformed(reason) => reason,
            };
            record_request(service, &app, &outcome("invalid"));
            return Some(error_response(adapter, 400, &format!("not {}: {reason}", adapter.settings.format.request.described_as)));
        }
    };
    service.metrics.record_duration(&PROMPT_INSPECTION_DURATION, &[], started.elapsed());
    service.record_detection(SIGNAL, &redaction.findings, &redaction.stats);
    if !redaction.blocked.is_empty() {
        finish(service, sink, &app, &redaction, &outcome("blocked"));
        return Some(blocked_response(adapter, &redaction.blocked));
    }
    let headers = upstream_headers(adapter, request);
    let path = upstream_path(adapter, route);
    let (answer, outcome) = if redaction.streams {
        stream_upstream(adapter, &path, &headers, &redaction, responder)
    } else {
        whole_upstream(adapter, &path, &headers, &redaction)
    };
    finish(service, sink, &app, &redaction, &outcome);
    answer
}

fn upstream_outcome(status: u16, streamed: bool) -> Outcome {
    let name = if is_success(status) { "forwarded" } else { "upstream_rejected" };
    Outcome { name, upstream_status: status, streamed }
}

fn unreachable(adapter: &PromptAdapter) -> (Option<Response>, Outcome) {
    (Some(error_response(adapter, 502, UNREACHABLE)), outcome("upstream_unavailable"))
}

fn whole_upstream(adapter: &PromptAdapter, path: &str, headers: &Headers, redaction: &PromptRedaction) -> (Option<Response>, Outcome) {
    match adapter.settings.upstream.send("POST", path, headers, &redaction.body) {
        Ok(upstream) => {
            let body = restore_body(&adapter.settings.format.reply, upstream.body, &redaction.restoration);
            (Some(pass_back(upstream.status, &upstream.headers, JSON, body)), upstream_outcome(upstream.status, false))
        }
        Err(_) => unreachable(adapter),
    }
}

fn stream_upstream(adapter: &PromptAdapter, path: &str, headers: &Headers, redaction: &PromptRedaction, responder: &mut Responder) -> (Option<Response>, Outcome) {
    let mut upstream = match adapter.settings.upstream.open("POST", path, headers, &redaction.body) {
        Ok(upstream) => upstream,
        Err(_) => return unreachable(adapter),
    };
    let is_event_stream = upstream.headers.get("Content-Type").is_some_and(|content_type| content_type.starts_with(EVENT_STREAM));
    if upstream.status != 200 || !is_event_stream {
        let body = match upstream.body.read_to_end(adapter.settings.max_body) {
            Ok(body) => body,
            Err(_) => return unreachable(adapter),
        };
        let restored = restore_body(&adapter.settings.format.reply, body, &redaction.restoration);
        return (Some(pass_back(upstream.status, &upstream.headers, JSON, restored)), upstream_outcome(upstream.status, false));
    }
    let mut client_headers = Headers::new();
    client_headers.add("Content-Type", EVENT_STREAM);
    client_headers.add("Cache-Control", "no-cache");
    if responder.start(200, &client_headers).is_err() {
        return (None, outcome("client_gone"));
    }
    let relayed = relay_events(&adapter.settings.format.reply, &mut upstream.body, &redaction.restoration, responder);
    let outcome = if relayed { upstream_outcome(200, true) } else { Outcome { name: "stream_broken", upstream_status: 200, streamed: true } };
    (None, outcome)
}

fn relay_events(format: &ReplyFormat, body: &mut http::BodyStream, restoration: &Restoration, responder: &mut Responder) -> bool {
    let mut restorer = SseRestorer::new(format, restoration);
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

fn record_request(service: &Service, app: &str, outcome: &Outcome) {
    service.metrics.add(&PROMPT_REQUESTS, &[("outcome", outcome.name), ("app", app)], 1.0);
}

fn finish(service: &Service, sink: &dyn TelemetrySink, app: &str, redaction: &PromptRedaction, outcome: &Outcome) {
    record_request(service, app, outcome);
    service.report(&redaction.findings, sink);
    let stats = &redaction.stats;
    log::info(
        "prompt request",
        &[
            ("app", Field::Text(app)),
            ("outcome", Field::Text(outcome.name)),
            ("texts", Field::Number((stats.cached + stats.analyzed) as u64)),
            ("analyzed", Field::Number(stats.analyzed as u64)),
            ("detect_ms", Field::Number(stats.elapsed.as_millis() as u64)),
            ("stand_ins", Field::Number(findings::values_redacted(&redaction.findings))),
            ("upstream", Field::Number(outcome.upstream_status as u64)),
            ("streamed", Field::Flag(outcome.streamed)),
        ],
    );
}
