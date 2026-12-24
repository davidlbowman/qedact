#[cfg(test)]
mod tests;

use std::time::Duration;

use engine::{Hit, TextOrigin};
use findings::{FindingKey, Findings, Trace};
use http::{Limits, Request, Response};
use service::listener::cannot_listen;
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::Field;

const SIGNAL: &str = "notes";
const FIELD: &str = "body";
const THREADS: usize = 4;
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 1 << 20;
const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(60);

pub struct NotesAdapter {
    pub listen: String,
}

impl Adapter for NotesAdapter {
    fn status(&self) -> Vec<(&'static str, Field<'_>)> {
        vec![("notes", Field::Text(&self.listen))]
    }

    fn serve(&self, service: &Service, sink: &dyn TelemetrySink) {
        let limits = Limits { max_head: MAX_HEAD, max_body: MAX_BODY };
        let handler = |request: &Request| redact_note(service, sink, request);
        if let Err(error) = http::serve(&self.listen, THREADS, limits, IDLE_CONNECTION_TIMEOUT, handler) {
            cannot_listen(&self.listen, &error);
        }
    }
}

fn findings_in(service: &Service, sender: &str, hits: &[Hit]) -> Findings {
    let mut findings = Findings::new();
    for tally in findings::tally(hits) {
        let key = FindingKey {
            signal: SIGNAL,
            service: sender.to_string(),
            instance: service.instance.clone(),
            field: FIELD.to_string(),
            redacted_code_location: String::new(),
            entity: tally.entity,
            detector: tally.detector,
            action: service.mode.action(),
        };
        findings::add(&mut findings, key, &Trace::NONE, tally.count, tally.highest_score);
    }
    findings
}

fn redact_note(service: &Service, sink: &dyn TelemetrySink, request: &Request) -> Response {
    if (request.method.as_str(), request.path()) != ("POST", "/notes") {
        return service.answer_health(request.path()).unwrap_or_else(|| Response::text(404, "POST /notes"));
    }
    if service.lifecycle.is_draining() {
        return Response::text(503, "qedact is shutting down");
    }
    let _in_flight = service.lifecycle.track_request();
    let Ok(note) = std::str::from_utf8(&request.body) else {
        return Response::text(400, "a note must be UTF-8 text");
    };
    let sender = request.headers.get("X-App").unwrap_or("unnamed-app");
    let origins = [TextOrigin { service: sender.to_string(), field: FIELD.to_string() }];
    let (hits_by_text, stats) = service.detection.inspect(|policy, detector| detector.analyze_from(&[note.to_string()], &origins, policy));
    let Some(hits) = hits_by_text.first() else {
        return Response::text(500, "the note wasn't scanned");
    };
    let findings = findings_in(service, sender, hits);
    service.record_detection(SIGNAL, &findings, &stats);
    service.report(&findings, sink);
    if service.mode.redacts() {
        Response::text(200, &engine::redact(note, hits))
    } else {
        Response::text(200, note)
    }
}
