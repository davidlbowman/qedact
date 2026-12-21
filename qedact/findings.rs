//! Findings, as OTLP log records of the service `qedact` and as lines of qedact's own log.

use std::collections::BTreeMap;

use otlp::Message;

use crate::redact::{Finding, Where};

fn unhex(text: &str) -> Vec<u8> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => 0,
    };
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        out.push(digit(bytes[i]) * 16 + digit(bytes[i + 1]));
        i += 2;
    }
    out
}

/// What a finding's log line says, as `redacted 2 PERSON in log.body of clinic-api`.
pub fn summary(at: &Where, f: &Finding, redacted: bool) -> String {
    let service = if at.service.is_empty() { "an unnamed service" } else { at.service.as_str() };
    let code = if at.code.is_empty() { String::new() } else { format!(", logged at {}", at.code) };
    format!("{} {} {} in {} of {service}{code}", if redacted { "redacted" } else { "found" }, f.count, at.entity, at.field)
}

/// An `ExportLogsServiceRequest` with a record for each finding, linked to the trace it was
/// found in.
pub fn request(findings: &BTreeMap<Where, Finding>, instance: &str, now: u64, redacted: bool) -> Vec<u8> {
    let mut scope = Message::new();
    scope.string(1, "qedact").string(2, env!("QEDACT_VERSION"));
    let mut scope_logs = Message::new();
    scope_logs.message(1, &scope);
    for (at, f) in findings {
        let mut body = Message::new();
        body.string(1, &summary(at, f, redacted));
        let mut record = Message::new();
        record
            .fixed64(1, now)
            .varint(2, 13)
            .string(3, "WARN")
            .message(5, &body)
            .string_attribute(6, "qedact.entity", &at.entity)
            .string_attribute(6, "qedact.field", &at.field)
            .string_attribute(6, "qedact.detector", &at.detector)
            .string_attribute(6, "qedact.signal", at.signal)
            .string_attribute(6, "qedact.action", if redacted { "redacted" } else { "flagged" })
            .string_attribute(6, "qedact.source.service", &at.service)
            .string_attribute(6, "qedact.source.instance", &at.instance)
            .string_attribute(6, "qedact.source.code", &at.code)
            .int_attribute(6, "qedact.count", f.count as i64)
            .double_attribute(6, "qedact.score", (f.score * 100.0).round() / 100.0);
        if !f.trace_id.is_empty() {
            record.bytes(9, &unhex(&f.trace_id));
        }
        if !f.span_id.is_empty() {
            record.bytes(10, &unhex(&f.span_id));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_back() {
        assert_eq!(unhex("0aff10"), vec![0x0a, 0xff, 0x10]);
    }
}
