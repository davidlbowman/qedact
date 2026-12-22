use otlp::build::{logs_request, Attributes, LogRecord, Severity};
use telemetry::identity;

use crate::owners::Owner;
use crate::{Finding, FindingKey, Findings, Mode};

pub fn summary(key: &FindingKey, finding: &Finding, mode: Mode) -> String {
    let verb = match mode {
        Mode::Redact => "redacted",
        Mode::Flag => "found",
    };
    let service = if key.service.is_empty() { "an unnamed service" } else { key.service.as_str() };
    let logged_at = if key.redacted_code_location.is_empty() { String::new() } else { format!(", logged at {}", key.redacted_code_location) };
    format!("{verb} {} {} in {} of {service}{logged_at}", finding.count, key.entity, key.field)
}

fn score_to_two_places(score: f64) -> f64 {
    (score * 100.0).round() / 100.0
}

pub fn export_request(findings: &Findings, owner_of: &dyn Fn(&FindingKey) -> Option<Owner>, instance: &str, now: u64, mode: Mode) -> Vec<u8> {
    let action = match mode {
        Mode::Redact => "redacted",
        Mode::Flag => "flagged",
    };
    let records: Vec<LogRecord> = findings
        .iter()
        .map(|(key, finding)| {
            let mut record = LogRecord::new(now);
            record
                .severity(Severity::Warn)
                .body(&summary(key, finding, mode))
                .string_attribute("qedact.entity", &key.entity)
                .string_attribute("qedact.field", &key.field)
                .string_attribute("qedact.detector", &key.detector)
                .string_attribute("qedact.signal", key.signal)
                .string_attribute("qedact.action", action)
                .string_attribute("qedact.source.service", &key.service)
                .string_attribute("qedact.source.instance", &key.instance)
                .string_attribute("qedact.source.code", &key.redacted_code_location)
                .int_attribute("qedact.count", finding.count as i64)
                .double_attribute("qedact.score", score_to_two_places(finding.highest_score));
            if let Some(owner) = owner_of(key) {
                record.string_attribute("qedact.owner.team", &owner.team);
                if !owner.contact.is_empty() {
                    record.string_attribute("qedact.owner.contact", &owner.contact);
                }
            }
            if let Some(trace_id) = hex::decode(&finding.first_trace_id).filter(|id| !id.is_empty()) {
                record.trace_id(&trace_id);
            }
            if let Some(span_id) = hex::decode(&finding.first_span_id).filter(|id| !id.is_empty()) {
                record.span_id(&span_id);
            }
            record.observed(now).event_name("qedact.finding");
            record
        })
        .collect();
    logs_request(&identity::resource(instance), &identity::scope(), &records)
}
