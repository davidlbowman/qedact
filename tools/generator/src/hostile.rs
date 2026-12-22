use otlp::build::{key_value, traces_request, Scope, Span, SpanKind, Value};
use otlp::field;
use otlp::Message;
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
    fn span(&self, trick: HostileTrick, attributes: &[Message], fields_appended: &Message) -> Span {
        let position = HostileTrick::ALL.iter().position(|each| *each == trick).unwrap_or(0) as u8;
        let mut hostile = Span::new(&self.trace_id, &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, self.batch as u8, position + 1]);
        hostile.name("GET /patients/{id}/labs").kind(SpanKind::Server).start(self.now - 50_000_000).end(self.now);
        for attribute in attributes {
            hostile.as_message_mut().message(field::span::ATTRIBUTES, attribute);
        }
        hostile.as_message_mut().append(fields_appended);
        hostile
    }
}

fn trace_id_of_run_and_batch(run: u32, batch: u64) -> Vec<u8> {
    let run_bytes = run.to_be_bytes();
    (0..16u8).map(|index| run_bytes[(index % 4) as usize] ^ (batch as u8) ^ index ^ 0x5a).collect()
}

pub fn resource_spans(run: u32, batch: u64) -> Vec<u8> {
    let trace = HostileTrace { trace_id: trace_id_of_run_and_batch(run, batch), batch, now: now_nanos() };
    let patient = |trick: HostileTrick| trick.patient(run, batch);
    let allowed_method = || key_value("http.request.method", &Value::string("GET"));
    let mut spans = Vec::new();

    let mut unknown_field = Message::new();
    unknown_field.string(FIELD_NUMBER_OTLP_SPANS_DO_NOT_DEFINE, &patient(HostileTrick::UnknownField).full_name());
    spans.push(trace.span(HostileTrick::UnknownField, &[allowed_method()], &unknown_field));

    let mut value_twice = Message::new();
    value_twice
        .string(field::key_value::KEY, "http.request.method")
        .message(field::key_value::VALUE, Value::string("GET").as_message())
        .message(field::key_value::VALUE, Value::string(&patient(HostileTrick::DuplicateValue).social_security_number).as_message());
    spans.push(trace.span(HostileTrick::DuplicateValue, &[value_twice], &Message::new()));

    let mut key_twice = Message::new();
    key_twice
        .string(field::key_value::KEY, "http.request.method")
        .string(field::key_value::KEY, "patient.mrn")
        .message(field::key_value::VALUE, Value::string(&patient(HostileTrick::DuplicateKey).medical_record_number).as_message());
    spans.push(trace.span(HostileTrick::DuplicateKey, &[key_twice], &Message::new()));

    let mut deeply_nested = Value::string(&patient(HostileTrick::DeeplyNested).full_name());
    for _ in 0..NESTING_DEPTH_FOR_THE_NESTED_TRICK {
        deeply_nested = Value::map(&[("mrn", deeply_nested)]);
    }
    spans.push(trace.span(HostileTrick::DeeplyNested, &[key_value("lab.panel", &deeply_nested)], &Message::new()));

    let route = format!("/patients/{}/labs", patient(HostileTrick::InAllowedValue).medical_record_number);
    spans.push(trace.span(HostileTrick::InAllowedValue, &[key_value("http.route", &Value::string(&route))], &Message::new()));

    traces_request(&resource(&format!("{run:08x}")), &Scope::unnamed(), &spans)
}
