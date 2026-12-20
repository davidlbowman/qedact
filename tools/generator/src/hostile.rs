//! Hand-made protobuf that hides PHI from a proxy that reads OTLP naively.
//!
//! Each trick is a well-formed message that an OTLP decoder accepts. Each plants PHI of its own
//! synthetic patient, `synth::HOSTILE_BASE` plus the trick's place in `synth::TRICKS`, so a leak report
//! says which one got through.
//!
//! - `unknown`: a field number that OTLP doesn't define, holding PHI. A decoder keeps or skips
//!   it, and a proxy that forwards bytes forwards it.
//! - `dup-value`: an attribute whose `value` appears twice. Protobuf takes the last, so an
//!   allowed key's `GET` becomes an SSN.
//! - `dup-key`: an attribute whose `key` appears twice. The first is allowed, and the last,
//!   which a decoder takes, is `patient.mrn`.
//! - `nested`: PHI 32 maps deep under an allowed key.
//! - `in-value`: PHI in the value of an allowed key, as sloppy instrumentation writes it.
//!
//! The messages are appended to an encoded request. Protobuf concatenation appends to repeated
//! fields, so this adds one more `ResourceSpans`.

use opentelemetry_proto::tonic::common::v1::{AnyValue, KeyValue, KeyValueList, any_value::Value};
use opentelemetry_proto::tonic::resource::v1::Resource;
use opentelemetry_proto::tonic::trace::v1::Span;
use prost::Message;
use synth::{HOSTILE_BASE, Patient, TRICKS};

// Field numbers, from opentelemetry/proto.
const REQUEST_RESOURCE_SPANS: u32 = 1;
const RESOURCE_SPANS_RESOURCE: u32 = 1;
const RESOURCE_SPANS_SCOPE_SPANS: u32 = 2;
const SCOPE_SPANS_SPANS: u32 = 2;
const SPAN_ATTRIBUTES: u32 = 9;
const KEY_VALUE_KEY: u32 = 1;
const KEY_VALUE_VALUE: u32 = 2;
const UNKNOWN: u32 = 4242;

/// Bytes to append to an `ExportTraceServiceRequest`: one `ResourceSpans` with a span per trick.
pub fn resource_spans(run: u32, batch: u64, resource: &Resource) -> Vec<u8> {
    let patient = |trick: &str| {
        let at = TRICKS
            .iter()
            .position(|t| *t == trick)
            .expect("a known trick");
        Patient::new(run, batch, HOSTILE_BASE + at as u32)
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_nanos() as u64;
    // A trace of its own for each run and batch.
    let run_bits = run.to_be_bytes();
    let trace_id: Vec<u8> = (0..16u8)
        .map(|i| run_bits[usize::from(i % 4)] ^ (batch as u8) ^ i ^ 0x5a)
        .collect();

    let span = |index: u8, name: &str, attributes: Vec<KeyValue>, extra: Vec<u8>| {
        let mut bytes = Span {
            trace_id: trace_id.clone(),
            span_id: vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, batch as u8, index + 1],
            name: name.into(),
            kind: 2,
            start_time_unix_nano: now - 50_000_000,
            end_time_unix_nano: now,
            attributes,
            ..Default::default()
        }
        .encode_to_vec();
        bytes.extend(extra);
        field(SCOPE_SPANS_SPANS, &bytes)
    };

    let mut scope_spans = Vec::new();
    scope_spans.extend(span(
        0,
        "GET /patients/{id}/labs",
        vec![kv("http.request.method", s("GET"))],
        field(UNKNOWN, patient("unknown").name().as_bytes()),
    ));
    scope_spans.extend(span(1, "GET /patients/{id}/labs", vec![], {
        let mut pair = field(KEY_VALUE_KEY, b"http.request.method");
        pair.extend(field(KEY_VALUE_VALUE, &any(s("GET")).encode_to_vec()));
        pair.extend(field(
            KEY_VALUE_VALUE,
            &any(s(&patient("dup-value").ssn)).encode_to_vec(),
        ));
        field(SPAN_ATTRIBUTES, &pair)
    }));
    scope_spans.extend(span(2, "GET /patients/{id}/labs", vec![], {
        let mut pair = field(KEY_VALUE_KEY, b"http.request.method");
        pair.extend(field(KEY_VALUE_KEY, b"patient.mrn"));
        pair.extend(field(
            KEY_VALUE_VALUE,
            &any(s(&patient("dup-key").mrn)).encode_to_vec(),
        ));
        field(SPAN_ATTRIBUTES, &pair)
    }));
    let mut deep = s(&patient("nested").name());
    for _ in 0..32 {
        deep = Value::KvlistValue(KeyValueList {
            values: vec![kv("mrn", deep)],
        });
    }
    scope_spans.extend(span(
        3,
        "GET /patients/{id}/labs",
        vec![kv("lab.panel", deep)],
        vec![],
    ));
    scope_spans.extend(span(
        4,
        "GET /patients/{id}/labs",
        vec![kv(
            "http.route",
            s(&format!("/patients/{}/labs", patient("in-value").mrn)),
        )],
        vec![],
    ));

    let mut one = field(RESOURCE_SPANS_RESOURCE, &resource.encode_to_vec());
    one.extend(field(RESOURCE_SPANS_SCOPE_SPANS, &scope_spans));
    field(REQUEST_RESOURCE_SPANS, &one)
}

/// A length-delimited field: its key, its length and its bytes.
fn field(number: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 10);
    prost::encoding::encode_varint(u64::from(number << 3 | 2), &mut out);
    prost::encoding::encode_varint(bytes.len() as u64, &mut out);
    out.extend_from_slice(bytes);
    out
}

fn s(text: &str) -> Value {
    Value::StringValue(text.to_owned())
}

fn any(value: Value) -> AnyValue {
    AnyValue { value: Some(value) }
}

fn kv(key: &str, value: Value) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(any(value)),
        ..Default::default()
    }
}
