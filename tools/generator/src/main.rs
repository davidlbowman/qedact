//! Sends OTLP/HTTP traces and logs that look like a clinic's, full of synthetic PHI.
//!
//! Every PHI value carries a canary, `phi-<run id>`, so `leakcheck` can search the backend for
//! anything that should have been redacted. The resource attribute `service.instance.id` is
//! `run-<run id>`, which is allowed through, so `leakcheck` can also find the run's data.
//!
//! The data is built from the protobuf types directly, not through an OTel SDK, so that PHI can
//! be put where real instrumentation sometimes puts it: span names, nested values, events,
//! status messages and log bodies.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::Ipv6Addr;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::common::v1::{
    AnyValue, ArrayValue, InstrumentationScope, KeyValue, KeyValueList, any_value::Value,
};
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs, SeverityNumber};
use opentelemetry_proto::tonic::resource::v1::Resource;
use opentelemetry_proto::tonic::trace::v1::{
    ResourceSpans, ScopeSpans, Span, Status, span::Event, span::SpanKind, status::StatusCode,
};
use prost::Message;

mod hostile;

#[derive(Parser)]
#[command(about = "Send synthetic clinic telemetry with planted PHI canaries over OTLP/HTTP")]
struct Args {
    /// Base URL of the OTLP/HTTP receiver: qedact, or the Collector to compare against.
    #[arg(long, env = "OTLP_ENDPOINT", default_value = "http://localhost:4318")]
    endpoint: String,
    /// Run id, eight hex digits. Random if not given.
    #[arg(long, env = "RUN_ID")]
    run_id: Option<String>,
    /// Patients per batch. Each gives one trace of three spans and two log records.
    #[arg(long, default_value_t = 5)]
    patients: u32,
    /// Seconds between batches. With 0, send one batch and exit.
    #[arg(long = "loop", env = "LOOP_SECONDS", default_value_t = 0)]
    loop_seconds: u64,
    /// Also send hand-made protobuf that hides PHI from a proxy that reads it naively.
    #[arg(long, env = "HOSTILE")]
    hostile: bool,
}

const FIRST: [&str; 6] = ["Avery", "Jordan", "Riley", "Morgan", "Casey", "Quinn"];
const LAST: [&str; 6] = ["Okafor", "Lindqvist", "Tanaka", "Moreau", "Haddad", "Novak"];

fn main() {
    let args = Args::parse();
    let run = args
        .run_id
        .clone()
        .unwrap_or_else(|| format!("{:08x}", random() as u32));
    assert!(
        run.len() == 8 && run.chars().all(|c| c.is_ascii_hexdigit()),
        "run id must be eight hex digits"
    );
    println!("run id {run}: canary phi-{run}, service.instance.id run-{run}");

    let mut batch = 0u64;
    loop {
        let (traces, logs) = build_batch(&run, batch, args.patients);
        let spans = traces.resource_spans[0].scope_spans[0].spans.len();
        let records = logs.resource_logs[0].scope_logs[0].log_records.len();
        let resource = traces.resource_spans[0]
            .resource
            .clone()
            .unwrap_or_default();
        let (mut traces, logs) = (traces.encode_to_vec(), logs.encode_to_vec());
        if args.hostile {
            traces.extend(hostile::resource_spans(&run, batch, &resource));
        }
        // A one-shot run may start before the receiver is up, so it retries for a few seconds.
        let attempts = if args.loop_seconds == 0 { 15 } else { 1 };
        let mut sent = Err(String::new());
        for attempt in 1..=attempts {
            sent = post(&args.endpoint, "/v1/traces", traces.clone())
                .and_then(|()| post(&args.endpoint, "/v1/logs", logs.clone()));
            if sent.is_ok() || attempt == attempts {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
        match sent {
            Ok(()) => println!("batch {batch}: sent {spans} spans and {records} log records"),
            Err(e) if args.loop_seconds > 0 => eprintln!("batch {batch}: {e}"),
            Err(e) => {
                eprintln!("batch {batch}: {e}");
                std::process::exit(1);
            }
        }
        if args.loop_seconds == 0 {
            return;
        }
        batch += 1;
        thread::sleep(Duration::from_secs(args.loop_seconds));
    }
}

fn post(endpoint: &str, path: &str, body: Vec<u8>) -> Result<(), String> {
    let url = format!("{}{path}", endpoint.trim_end_matches('/'));
    ureq::post(&url)
        .header("Content-Type", "application/x-protobuf")
        .send(&body[..])
        .map(|_| ())
        .map_err(|e| format!("POST {url}: {e}"))
}

/// One synthetic patient. Every field is PHI and carries the run's canary.
struct Patient {
    name: String,
    mrn: String,
    email: String,
    dob: String,
    address: Ipv6Addr,
}

impl Patient {
    fn new(run: &str, batch: u64, index: u32) -> Self {
        let tag = format!("phi-{run}-{batch}-{index}");
        let first = FIRST[index as usize % FIRST.len()];
        let last = LAST[(index as usize / FIRST.len() + batch as usize) % LAST.len()];
        let run_bits = u32::from_str_radix(run, 16).expect("run id is hex");
        Patient {
            name: format!("{first} {last} {tag}"),
            mrn: format!("MRN-{tag}"),
            email: format!(
                "{}.{}.{tag}@example.org",
                first.to_lowercase(),
                last.to_lowercase()
            ),
            dob: format!(
                "19{:02}-0{}-1{} {tag}",
                40 + index % 50,
                1 + index % 9,
                index % 10
            ),
            // 2001:db8::/32 is reserved for documentation. leakcheck looks for these too.
            address: canary_address(run_bits, index),
        }
    }
}

/// The documentation address that carries a run's canary, as leakcheck recomputes it.
fn canary_address(run_bits: u32, index: u32) -> Ipv6Addr {
    Ipv6Addr::new(
        0x2001,
        0x0db8,
        0xc0de,
        (run_bits >> 16) as u16,
        run_bits as u16,
        0,
        0,
        index as u16 + 1,
    )
}

fn build_batch(
    run: &str,
    batch: u64,
    patients: u32,
) -> (ExportTraceServiceRequest, ExportLogsServiceRequest) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_nanos() as u64;
    let mut spans = Vec::new();
    let mut records = Vec::new();

    for index in 0..patients {
        let p = Patient::new(run, batch, index);
        let trace_id = random_bytes::<16>();
        let (server_id, db_id, render_id) = (
            random_bytes::<8>(),
            random_bytes::<8>(),
            random_bytes::<8>(),
        );
        let start = now - 250_000_000 + u64::from(index) * 1_000_000;

        // A well-instrumented server span, whose attributes still hold PHI.
        spans.push(Span {
            trace_id: trace_id.to_vec(),
            span_id: server_id.to_vec(),
            name: "GET /patients/{id}/labs".into(),
            kind: SpanKind::Server as i32,
            start_time_unix_nano: start,
            end_time_unix_nano: start + 180_000_000,
            attributes: vec![
                kv("http.request.method", s("GET")),
                kv("http.route", s("/patients/{id}/labs")),
                kv("http.response.status_code", Value::IntValue(200)),
                kv("url.scheme", s("https")),
                kv("url.path", s(&format!("/patients/{}/labs", p.mrn))),
                kv("url.query", s(&format!("dob={}&include=all", p.dob))),
                kv("client.address", s(&p.address.to_string())),
                kv("user_agent.original", s("ClinicPortal/4.2 (iPad)")),
                kv("enduser.id", s(&p.email)),
                kv("patient.mrn", s(&p.mrn)),
                kv("patient.name", s(&p.name)),
                // PHI nested in a map, and in an array.
                kv(
                    "patient",
                    Value::KvlistValue(KeyValueList {
                        values: vec![kv("mrn", s(&p.mrn)), kv("dob", s(&p.dob))],
                    }),
                ),
                kv(
                    "http.request.header.x-patient-id",
                    Value::ArrayValue(ArrayValue {
                        values: vec![any(s(&p.mrn))],
                    }),
                ),
            ],
            status: Some(Status {
                code: StatusCode::Ok as i32,
                message: String::new(),
            }),
            ..Default::default()
        });

        // A database span whose query text holds PHI.
        spans.push(Span {
            trace_id: trace_id.to_vec(),
            span_id: db_id.to_vec(),
            parent_span_id: server_id.to_vec(),
            name: "SELECT clinic.lab_results".into(),
            kind: SpanKind::Client as i32,
            start_time_unix_nano: start + 20_000_000,
            end_time_unix_nano: start + 90_000_000,
            attributes: vec![
                kv("db.system.name", s("postgresql")),
                kv("db.namespace", s("clinic")),
                kv("db.operation.name", s("SELECT")),
                kv("db.collection.name", s("lab_results")),
                kv(
                    "db.query.text",
                    s(&format!(
                        "SELECT * FROM lab_results WHERE mrn = '{}'",
                        p.mrn
                    )),
                ),
            ],
            ..Default::default()
        });

        // Sloppy instrumentation: PHI in the span's name, an event and its status.
        let error = format!("no consent on file for {} ({})", p.name, p.mrn);
        spans.push(Span {
            trace_id: trace_id.to_vec(),
            span_id: render_id.to_vec(),
            parent_span_id: server_id.to_vec(),
            name: format!("render lab report for {}", p.name),
            kind: SpanKind::Internal as i32,
            start_time_unix_nano: start + 100_000_000,
            end_time_unix_nano: start + 170_000_000,
            events: vec![Event {
                time_unix_nano: start + 160_000_000,
                name: "exception".into(),
                attributes: vec![
                    kv("exception.type", s("ConsentError")),
                    kv("exception.message", s(&error)),
                ],
                ..Default::default()
            }],
            status: Some(Status {
                code: StatusCode::Error as i32,
                message: error.clone(),
            }),
            ..Default::default()
        });

        records.push(LogRecord {
            time_unix_nano: start + 175_000_000,
            observed_time_unix_nano: start + 175_000_000,
            severity_number: SeverityNumber::Info as i32,
            severity_text: "INFO".into(),
            event_name: "lab.results.ready".into(),
            body: Some(any(s(&format!(
                "lab results ready for {} ({})",
                p.name, p.mrn
            )))),
            attributes: vec![
                kv("patient.mrn", s(&p.mrn)),
                kv("patient.email", s(&p.email)),
                kv("lab.panel", s("CMP")),
            ],
            trace_id: trace_id.to_vec(),
            span_id: server_id.to_vec(),
            ..Default::default()
        });
        records.push(LogRecord {
            time_unix_nano: start + 165_000_000,
            observed_time_unix_nano: start + 165_000_000,
            severity_number: SeverityNumber::Error as i32,
            severity_text: "ERROR".into(),
            body: Some(any(s(&error))),
            attributes: vec![kv("exception.type", s("ConsentError"))],
            trace_id: trace_id.to_vec(),
            span_id: render_id.to_vec(),
            ..Default::default()
        });
    }

    let resource = Resource {
        attributes: vec![
            kv("service.name", s("clinic-api")),
            kv("service.instance.id", s(&format!("run-{run}"))),
            kv("deployment.environment.name", s("demo")),
        ],
        ..Default::default()
    };
    let scope = InstrumentationScope {
        name: "qedact.generator".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    };
    let traces = ExportTraceServiceRequest {
        resource_spans: vec![ResourceSpans {
            resource: Some(resource.clone()),
            scope_spans: vec![ScopeSpans {
                scope: Some(scope.clone()),
                spans,
                ..Default::default()
            }],
            ..Default::default()
        }],
    };
    let logs = ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some(resource),
            scope_logs: vec![ScopeLogs {
                scope: Some(scope),
                log_records: records,
                ..Default::default()
            }],
            ..Default::default()
        }],
    };
    (traces, logs)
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

/// Random enough for trace ids and run ids; this is test data, not cryptography.
fn random() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    hasher.finish()
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    for chunk in out.chunks_mut(8) {
        let word = random().to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
    out
}
