use http::{Request, Response};
use json::Value;

use crate::inspection::{Inspection, Inspector, View};
use crate::page::{content_security_policy, PAGE};
use crate::reasons::reason;

pub const LARGEST_TEXT: usize = 64 * 1024;
pub const LARGEST_REQUEST: usize = 1024 * 1024;
const LOCAL_NAMES: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

pub struct Playground {
    inspector: Inspector,
    content_security_policy: String,
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(name, member)| (name.to_string(), member)).collect())
}

fn text(value: &str) -> Value {
    Value::String(value.to_string())
}

fn json_response(status: u16, value: &Value) -> Response {
    Response::new(status, "application/json", json::to_string(value).into_bytes())
}

fn problem(status: u16, message: &str) -> Response {
    json_response(status, &object(vec![("error", text(message))]))
}

fn is_local(host: &str) -> bool {
    LOCAL_NAMES.iter().any(|name| {
        host.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.strip_prefix(':').is_some_and(|port| port.chars().all(|character| character.is_ascii_digit())))
    })
}

fn is_json(request: &Request) -> bool {
    let content_type = request.headers.get("Content-Type").unwrap_or_default();
    content_type.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/json")
}

pub fn inspection_json(source: &str, inspection: &Inspection, model_names: &[String]) -> Value {
    let mut segments = Vec::new();
    let mut at = 0;
    for finding in &inspection.findings {
        let hit = &finding.hit;
        if at < hit.start {
            segments.push(object(vec![("text", text(&source[at..hit.start]))]));
        }
        let why = reason(hit, model_names);
        segments.push(object(vec![
            ("text", text(&source[hit.start..hit.end])),
            ("replacement", text(&finding.replacement)),
            ("type", text(&hit.entity)),
            ("score", Value::Number(format!("{:.2}", hit.score))),
            ("detector", text(&hit.detector)),
            ("source", text(why.source)),
            ("reason", text(&why.explanation)),
        ]));
        at = hit.end;
    }
    if at < source.len() {
        segments.push(object(vec![("text", text(&source[at..]))]));
    }
    object(vec![
        ("segments", Value::Array(segments)),
        ("redacted", text(&inspection.redacted)),
        ("milliseconds", Value::Number(format!("{:.1}", inspection.elapsed.as_secs_f64() * 1000.0))),
    ])
}

impl Playground {
    pub fn new(inspector: Inspector) -> Playground {
        Playground { inspector, content_security_policy: content_security_policy(PAGE) }
    }

    pub fn answer(&self, request: &Request) -> Response {
        let mut response = self.route(request);
        for (name, value) in [
            ("Content-Security-Policy", self.content_security_policy.as_str()),
            ("Cache-Control", "no-store"),
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Cross-Origin-Opener-Policy", "same-origin"),
        ] {
            response.headers.add(name, value);
        }
        response
    }

    fn route(&self, request: &Request) -> Response {
        if !request.headers.get("Host").is_some_and(is_local) {
            return problem(403, "The playground answers only at localhost or 127.0.0.1.");
        }
        match (request.method.as_str(), request.path()) {
            ("GET", "/") => Response::new(200, "text/html; charset=utf-8", PAGE.as_bytes().to_vec()),
            ("GET", "/healthz") => Response::text(200, "ok"),
            ("GET", "/coverage") => self.coverage(),
            ("POST", "/inspect") => self.inspect(request),
            _ => problem(404, "There is nothing at this address."),
        }
    }

    fn coverage(&self) -> Response {
        let coverage = &self.inspector.coverage;
        let value = object(vec![
            ("level", text(coverage.level)),
            ("headline", text(&coverage.headline)),
            ("detail", text(coverage.detail)),
            ("command", coverage.command.map_or(Value::Null, text)),
            ("models", Value::Array(coverage.models.iter().map(|name| text(name)).collect())),
        ]);
        json_response(200, &value)
    }

    fn inspect(&self, request: &Request) -> Response {
        if !is_json(request) {
            return problem(415, "Send the text as application/json.");
        }
        let parsed = std::str::from_utf8(&request.body).ok().and_then(|body| json::parse(body).ok());
        let Some(body) = parsed else { return problem(400, "The request isn't valid JSON.") };
        let Some(source) = body.get("text").and_then(Value::as_str) else { return problem(400, "The request has no text.") };
        let Some(view) = body.get("mode").and_then(Value::as_str).and_then(View::from_name) else {
            return problem(400, "The mode must be telemetry, prompt or strict.");
        };
        if source.len() > LARGEST_TEXT {
            return problem(413, "That's more than 64 KB. Paste a shorter piece.");
        }
        let inspection = self.inspector.inspect(source, view);
        json_response(200, &inspection_json(source, &inspection, &self.inspector.coverage.models))
    }
}
