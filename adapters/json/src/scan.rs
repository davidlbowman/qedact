use std::borrow::Cow;
use std::time::Instant;

use findings::{Action, Findings};
use http::{Request, Response};
use json::Value;
use json_redaction::{Change, Found, Inspected, Replacement, Reporting};
use service::incoming::{decoded_body, named_app, printable_name};
use service::{Service, TelemetrySink};
use telemetry::log::{self, Field};

use crate::authorization::is_authorized;
use crate::configuration::Settings;
use crate::metrics::{JSON_REQUESTS, JSON_SCAN_DURATION};
use crate::options::{Format, Options};

const SIGNAL: &str = "json";
const SCAN_PATH: &str = "/v1/scan";
const APP_HEADER: &str = "X-App";
const MOST_STAND_INS: usize = 20_000;

struct Refusal {
    status: u16,
    outcome: &'static str,
    reason: String,
}

fn refusal(status: u16, outcome: &'static str, reason: &str) -> Refusal {
    Refusal { status, outcome, reason: reason.to_string() }
}

fn invalid(reason: &str) -> Refusal {
    refusal(400, "invalid", reason)
}

fn error_response(status: u16, reason: &str) -> Response {
    let error = Value::Object(vec![("error".to_string(), Value::String(reason.to_string()))]);
    Response::new(status, "application/json", json::to_string(&error).into_bytes())
}

fn refusal_response(refusal: &Refusal) -> Response {
    let mut response = error_response(refusal.status, &refusal.reason);
    match refusal.status {
        401 => response.headers.add("WWW-Authenticate", "Bearer"),
        503 => response.headers.add("Connection", "close"),
        _ => {}
    }
    response
}

pub fn answer(settings: &Settings, service: &Service, sink: &dyn TelemetrySink, request: &Request) -> Response {
    match (request.method.as_str(), request.path()) {
        ("POST", SCAN_PATH) => {}
        (_, SCAN_PATH) => return error_response(405, "use POST"),
        ("GET", path) => return service.answer_health(path).unwrap_or_else(|| error_response(404, "qedact's JSON API serves /v1/scan")),
        _ => return error_response(404, "qedact's JSON API serves /v1/scan"),
    }
    if !is_authorized(settings.token.as_deref(), &request.headers) {
        record_request(service, "", "unauthorized");
        return refusal_response(&refusal(401, "unauthorized", "send the token as Authorization: Bearer TOKEN"));
    }
    let app = named_app(request.headers.get(APP_HEADER).map(printable_name).into_iter());
    if service.lifecycle.is_draining() {
        record_request(service, &app, "draining");
        return refusal_response(&refusal(503, "draining", "qedact is shutting down"));
    }
    let _in_flight = service.lifecycle.track_request();
    match scan(settings, service, sink, request, &app) {
        Ok(response) => {
            record_request(service, &app, "scanned");
            response
        }
        Err(refusal) => {
            record_request(service, &app, refusal.outcome);
            refusal_response(&refusal)
        }
    }
}

fn record_request(service: &Service, app: &str, outcome: &str) {
    service.metrics.add(&JSON_REQUESTS, &[("outcome", outcome), ("app", app)], 1.0);
}

fn parsed(text: &str, place: &str) -> Result<Value, Refusal> {
    json::parse(text).map_err(|error| invalid(&format!("{place} isn't JSON: {} at byte {}", error.reason, error.at)))
}

fn documents(format: Format, body: Vec<u8>) -> Result<Vec<Value>, Refusal> {
    let text = String::from_utf8(body).map_err(|_| invalid("the body isn't UTF-8"))?;
    match format {
        Format::Text => Ok(vec![Value::String(text)]),
        Format::Json => Ok(vec![parsed(&text, "the body")?]),
        Format::JsonLines => {
            let lines = text.split('\n').enumerate().filter(|(_, line)| !line.trim().is_empty());
            lines.map(|(index, line)| parsed(line, &format!("line {}", index + 1))).collect()
        }
    }
}

fn scan(settings: &Settings, service: &Service, sink: &dyn TelemetrySink, request: &Request, app: &str) -> Result<Response, Refusal> {
    let started = Instant::now();
    let options = Options::parse(&request.target).map_err(invalid)?;
    let replacement = match (&settings.stand_in_key, options.stand_ins) {
        (_, false) => Replacement::Labels,
        (Some(key), true) => Replacement::StandIns(key),
        (None, true) => return Err(invalid("stand-ins need a key, and QEDACT_JSON_KEY is unset")),
    };
    let format = Format::of(request.headers.get("Content-Type"))
        .ok_or_else(|| refusal(415, "invalid", "send application/json, application/x-ndjson or text/plain"))?;
    let body = decoded_body(request, settings.max_body).map_err(|unreadable| refusal(unreadable.status, unreadable.outcome, unreadable.reason))?;
    let documents = documents(format, body)?;
    let inspected = service
        .detection
        .inspect(|policy, detector| json_redaction::inspect(policy, detector, app, documents))
        .map_err(|error| refusal(413, "too_large", error.reason()))?;
    if options.stand_ins && inspected.values_found() > MOST_STAND_INS {
        return Err(refusal(413, "too_large", "more values than stand-ins can be made for in one request; send fewer documents, or ask for labels"));
    }
    let action = if options.findings_only { Action::Flagged } else { service.mode.action() };
    report(service, sink, app, &inspected, action);
    let response = Response::new(200, format.of_answer(), answer_body(service, format, options, replacement, &inspected).into_bytes());
    service.metrics.record_duration(&JSON_SCAN_DURATION, &[], started.elapsed());
    Ok(response)
}

fn report(service: &Service, sink: &dyn TelemetrySink, app: &str, inspected: &Inspected, action: Action) {
    let reporting = Reporting { signal: SIGNAL, app, instance: &service.instance, field_prefix: "" };
    let mut findings = Findings::new();
    for found in inspected.found.iter().flatten() {
        reporting.add(&mut findings, found, action);
    }
    service.record_detection(SIGNAL, &findings, &inspected.stats);
    if !findings.is_empty() {
        service.report(&findings, sink);
    }
    log::info(
        "json scan",
        &[
            ("app", Field::Text(app)),
            ("documents", Field::Number(inspected.found.len() as u64)),
            ("texts", Field::Number((inspected.stats.cached + inspected.stats.analyzed) as u64)),
            ("analyzed", Field::Number(inspected.stats.analyzed as u64)),
            ("detect_ms", Field::Number(inspected.stats.elapsed.as_millis() as u64)),
            ("found", Field::Number(inspected.values_found() as u64)),
        ],
    );
}

fn write_finding(out: &mut String, found: &Found) {
    out.push_str("{\"path\":");
    json::write_string(out, &found.path);
    out.push_str(",\"in\":");
    json::write_string(out, found.part.name());
    out.push_str(",\"entity\":");
    json::write_string(out, &found.hit.entity);
    out.push_str(",\"detector\":");
    json::write_string(out, &found.hit.detector);
    out.push_str(&format!(",\"score\":{:.2},\"start\":{},\"end\":{}}}", found.hit.score, found.hit.start, found.hit.end));
}

fn answer_body(service: &Service, format: Format, options: Options, replacement: Replacement, inspected: &Inspected) -> String {
    let redacts = service.mode.redacts();
    let documents: Option<Cow<[Value]>> = match (options.findings_only, redacts) {
        (true, _) => None,
        (false, true) => Some(Cow::Owned(inspected.redacted(replacement, &|_, _| Change::Replace))),
        (false, false) => Some(Cow::Borrowed(inspected.originals())),
    };
    let mut body = String::new();
    for (index, found) in inspected.found.iter().enumerate() {
        body.push('{');
        if let Some(document) = documents.as_ref().and_then(|documents| documents.get(index)) {
            body.push_str(&format!("\"redacted\":{redacts},\"document\":"));
            json::write(&mut body, document);
            body.push(',');
        }
        body.push_str("\"findings\":[");
        for (position, found) in found.iter().enumerate() {
            if position > 0 {
                body.push(',');
            }
            write_finding(&mut body, found);
        }
        body.push_str("]}");
        if format == Format::JsonLines {
            body.push('\n');
        }
    }
    body
}
