use otlp::Message;
use synth::telemetry::{key_value, map_value, span_kind, string_value};
use synth::HostileTrick;

use crate::{now_nanos, resource};

const FIELD_NUMBER_OTLP_SPANS_DO_NOT_DEFINE: u64 = 4242;
const NESTING_DEPTH_FOR_THE_NESTED_TRICK: usize = 32;

struct HostileTrace {
    trace_id: Vec<u8>,
    batch: u64,
    now: u64,
}

impl HostileTrace {
    fn span(&self, trick: HostileTrick, attributes: &[Message], whole_fields_appended: &[u8]) -> Message {
        let position = HostileTrick::ALL.iter().position(|each| *each == trick).unwrap_or(0) as u8;
        let mut span = Message::new();
        span.bytes(1, &self.trace_id)
            .bytes(2, &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, self.batch as u8, position + 1])
            .string(5, "GET /patients/{id}/labs")
            .varint(6, span_kind::SERVER)
            .fixed64(7, self.now - 50_000_000)
            .fixed64(8, self.now);
        for attribute in attributes {
            span.message(9, attribute);
        }
        span.raw(whole_fields_appended);
        span
    }
}

fn trace_id_of_run_and_batch(run: u32, batch: u64) -> Vec<u8> {
    let run_bytes = run.to_be_bytes();
    (0..16u8).map(|index| run_bytes[(index % 4) as usize] ^ (batch as u8) ^ index ^ 0x5a).collect()
}

pub fn resource_spans(run: u32, batch: u64) -> Vec<u8> {
    let trace = HostileTrace { trace_id: trace_id_of_run_and_batch(run, batch), batch, now: now_nanos() };
    let patient = |trick: HostileTrick| trick.patient(run, batch);
    let allowed_method = || key_value("http.request.method", &string_value("GET"));
    let mut scope_spans = Message::new();

    let mut unknown_field = Message::new();
    unknown_field.string(FIELD_NUMBER_OTLP_SPANS_DO_NOT_DEFINE, &patient(HostileTrick::UnknownField).full_name());
    scope_spans.message(2, &trace.span(HostileTrick::UnknownField, &[allowed_method()], &unknown_field.into_bytes()));

    let mut value_twice = Message::new();
    value_twice
        .string(1, "http.request.method")
        .message(2, &string_value("GET"))
        .message(2, &string_value(&patient(HostileTrick::DuplicateValue).social_security_number));
    scope_spans.message(2, &trace.span(HostileTrick::DuplicateValue, &[value_twice], &[]));

    let mut key_twice = Message::new();
    key_twice
        .string(1, "http.request.method")
        .string(1, "patient.mrn")
        .message(2, &string_value(&patient(HostileTrick::DuplicateKey).medical_record_number));
    scope_spans.message(2, &trace.span(HostileTrick::DuplicateKey, &[key_twice], &[]));

    let mut deeply_nested = string_value(&patient(HostileTrick::DeeplyNested).full_name());
    for _ in 0..NESTING_DEPTH_FOR_THE_NESTED_TRICK {
        deeply_nested = map_value(&[key_value("mrn", &deeply_nested)]);
    }
    scope_spans.message(2, &trace.span(HostileTrick::DeeplyNested, &[key_value("lab.panel", &deeply_nested)], &[]));

    let route = format!("/patients/{}/labs", patient(HostileTrick::InAllowedValue).medical_record_number);
    scope_spans.message(2, &trace.span(HostileTrick::InAllowedValue, &[key_value("http.route", &string_value(&route))], &[]));

    let mut resource_spans = Message::new();
    resource_spans.message(1, &resource(&format!("{run:08x}"))).message(2, &scope_spans);
    let mut request = Message::new();
    request.message(1, &resource_spans);
    request.into_bytes()
}
