//! Hand-made protobuf that hides PHI from a proxy that reads OTLP naively.
//!
//! Each trick is a well-formed message that an OTLP decoder accepts. Each plants PHI of its own
//! synthetic patient, `synth::HOSTILE_BASE` plus the trick's place in `synth::TRICKS`, so a leak
//! report says which one got through.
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

use otlp::Message;
use synth::{Patient, HOSTILE_BASE, TRICKS};

use crate::{kv, map, now_nanos, resource, s};

/// A field number that OTLP's `Span` doesn't define.
const UNKNOWN: u64 = 4242;

fn patient(run: u32, batch: u64, trick: &str) -> Patient {
    let mut at = 0;
    for (i, t) in TRICKS.iter().enumerate() {
        if *t == trick {
            at = i as u32;
        }
    }
    Patient::new(run, batch, HOSTILE_BASE + at)
}

/// Bytes to append to an `ExportTraceServiceRequest`: one `ResourceSpans` with a span per trick.
pub fn resource_spans(run: u32, batch: u64) -> Vec<u8> {
    let now = now_nanos();
    // A trace of its own for each run and batch.
    let run_bytes = run.to_be_bytes();
    let trace_id: Vec<u8> = (0..16u8).map(|i| run_bytes[(i % 4) as usize] ^ (batch as u8) ^ i ^ 0x5a).collect();
    let span = |index: u8, attributes: &[Message], extra: &[u8]| {
        let mut m = Message::new();
        m.bytes(1, &trace_id)
            .bytes(2, &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, batch as u8, index + 1])
            .string(5, "GET /patients/{id}/labs")
            .varint(6, 2)
            .fixed64(7, now - 50_000_000)
            .fixed64(8, now);
        for a in attributes {
            m.message(9, a);
        }
        m.raw(extra);
        m
    };
    let mut scope_spans = Message::new();

    let mut unknown = Message::new();
    unknown.string(UNKNOWN, &patient(run, batch, "unknown").name());
    scope_spans.message(2, &span(0, &[kv("http.request.method", &s("GET"))], &unknown.into_bytes()));

    let mut pair = Message::new();
    pair.string(1, "http.request.method").message(2, &s("GET")).message(2, &s(&patient(run, batch, "dup-value").ssn));
    scope_spans.message(2, &span(1, &[pair], &[]));

    let mut pair = Message::new();
    pair.string(1, "http.request.method").string(1, "patient.mrn").message(2, &s(&patient(run, batch, "dup-key").mrn));
    scope_spans.message(2, &span(2, &[pair], &[]));

    let mut deep = s(&patient(run, batch, "nested").name());
    for _ in 0..32 {
        deep = map(&[kv("mrn", &deep)]);
    }
    scope_spans.message(2, &span(3, &[kv("lab.panel", &deep)], &[]));

    let route = format!("/patients/{}/labs", patient(run, batch, "in-value").mrn);
    scope_spans.message(2, &span(4, &[kv("http.route", &s(&route))], &[]));

    let mut one = Message::new();
    one.message(1, &resource(&format!("{run:08x}"))).message(2, &scope_spans);
    let mut request = Message::new();
    request.message(1, &one);
    request.into_bytes()
}
