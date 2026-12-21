use otlp::Message;
use redaction::{Finding, FindingKey, Findings, Mode};

const SEVERITY_WARN: u64 = 13;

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

pub fn export_request(findings: &Findings, instance: &str, now: u64, mode: Mode) -> Vec<u8> {
    let action = match mode {
        Mode::Redact => "redacted",
        Mode::Flag => "flagged",
    };
    let mut scope = Message::new();
    scope.string(1, "qedact").string(2, env!("QEDACT_VERSION"));
    let mut scope_logs = Message::new();
    scope_logs.message(1, &scope);
    for (key, finding) in findings {
        let mut body = Message::new();
        body.string(1, &summary(key, finding, mode));
        let mut record = Message::new();
        record
            .fixed64(1, now)
            .varint(2, SEVERITY_WARN)
            .string(3, "WARN")
            .message(5, &body)
            .string_attribute(6, "qedact.entity", &key.entity)
            .string_attribute(6, "qedact.field", &key.field)
            .string_attribute(6, "qedact.detector", &key.detector)
            .string_attribute(6, "qedact.signal", key.signal)
            .string_attribute(6, "qedact.action", action)
            .string_attribute(6, "qedact.source.service", &key.service)
            .string_attribute(6, "qedact.source.instance", &key.instance)
            .string_attribute(6, "qedact.source.code", &key.redacted_code_location)
            .int_attribute(6, "qedact.count", finding.count as i64)
            .double_attribute(6, "qedact.score", score_to_two_places(finding.highest_score));
        if let Some(trace_id) = hex::decode(&finding.first_trace_id).filter(|id| !id.is_empty()) {
            record.bytes(9, &trace_id);
        }
        if let Some(span_id) = hex::decode(&finding.first_span_id).filter(|id| !id.is_empty()) {
            record.bytes(10, &span_id);
        }
        record.fixed64(11, now).string(12, "qedact.finding");
        scope_logs.message(2, &record);
    }
    let mut resource = Message::new();
    resource.string_attribute(1, "service.name", "qedact").string_attribute(1, "service.instance.id", instance);
    let mut resource_logs = Message::new();
    resource_logs.message(1, &resource).message(2, &scope_logs);
    let mut request = Message::new();
    request.message(1, &resource_logs);
    request.into_bytes()
}
