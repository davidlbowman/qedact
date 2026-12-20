//! Sends OTLP/HTTP traces and logs that look like a clinic's, with synthetic PHI logged the ways
//! it gets logged by accident: in log messages, error text, JSON dumps, SQL, URLs, span names and
//! attributes.
//!
//! The patients come from the `synth` crate, a pure function of the run id, so `leakcheck` can
//! rebuild every planted value and search the backend for it. The resource attribute
//! `service.instance.id` is `run-<run id>`, so `leakcheck` can find the run's data.
//!
//! The data is built from the protobuf types directly, not through an OTel SDK, so that PHI can
//! be put wherever real instrumentation sometimes puts it.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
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
use synth::Patient;

mod hostile;

#[derive(Parser)]
#[command(about = "Send synthetic clinic telemetry with planted PHI over OTLP/HTTP")]
struct Args {
    /// Base URL of the OTLP/HTTP receiver.
    #[arg(long, env = "OTLP_ENDPOINT", default_value = "http://localhost:4318")]
    endpoint: String,
    /// Run id, eight hex digits. Random if not given.
    #[arg(long, env = "RUN_ID")]
    run_id: Option<String>,
    /// Patients per batch. Each gives one trace of three spans and four log records.
    #[arg(long, env = "PATIENTS", default_value_t = 5)]
    patients: u32,
    /// Seconds between batches. With 0, send one batch and exit.
    #[arg(long = "loop", env = "LOOP_SECONDS", default_value_t = 0)]
    loop_seconds: u64,
    /// Also send hand-made protobuf that hides PHI from a proxy that reads it naively.
    #[arg(long, env = "HOSTILE")]
    hostile: bool,
}

fn main() {
    let args = Args::parse();
    let run = args
        .run_id
        .clone()
        .unwrap_or_else(|| format!("{:08x}", random() as u32));
    let run_bits = u32::from_str_radix(&run, 16)
        .ok()
        .filter(|_| run.len() == 8)
        .unwrap_or_else(|| {
            eprintln!("run id must be eight hex digits");
            std::process::exit(2)
        });
    println!("run id {run}: service.instance.id run-{run}");

    let mut batch = 0u64;
    loop {
        let (traces, logs) = build_batch(&run, run_bits, batch, args.patients);
        let spans = traces.resource_spans[0].scope_spans[0].spans.len();
        let records = logs.resource_logs[0].scope_logs[0].log_records.len();
        let resource = traces.resource_spans[0]
            .resource
            .clone()
            .unwrap_or_default();
        let (mut traces, logs) = (traces.encode_to_vec(), logs.encode_to_vec());
        if args.hostile {
            traces.extend(hostile::resource_spans(run_bits, batch, &resource));
        }
        // A one-shot run may start before the receiver is up, so it retries for a while.
        let attempts = if args.loop_seconds == 0 { 30 } else { 1 };
        let mut sent = Err(String::new());
        for attempt in 1..=attempts {
            sent = post(&args.endpoint, "/v1/traces", traces.clone())
                .and_then(|()| post(&args.endpoint, "/v1/logs", logs.clone()));
            if sent.is_ok() || attempt == attempts {
                break;
            }
            thread::sleep(Duration::from_secs(2));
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

fn build_batch(
    run: &str,
    run_bits: u32,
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
        let p = Patient::new(run_bits, batch, index);
        let name = p.name();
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
                kv("url.query", s(&format!("dob={}&include=all", p.dob_iso()))),
                kv("client.address", s(&p.ip.to_string())),
                kv("user_agent.original", s("ClinicPortal/4.2 (iPad)")),
                kv("enduser.id", s(&p.email)),
                kv("patient.mrn", s(&p.mrn)),
                kv("patient.name", s(&name)),
                // PHI nested in a map, and in an array.
                kv(
                    "patient",
                    Value::KvlistValue(KeyValueList {
                        values: vec![
                            kv("mrn", s(&p.mrn)),
                            kv("dob", s(&p.dob_iso())),
                            kv("address", s(&format!("{}, {}", p.street, p.city))),
                        ],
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
                        "SELECT * FROM lab_results WHERE mrn = '{}' AND ssn = '{}'",
                        p.mrn, p.ssn
                    )),
                ),
            ],
            ..Default::default()
        });

        // Sloppy instrumentation: PHI in the span's name, an event and its status.
        let error = format!(
            "no consent on file for {name}, born {}, MRN {}",
            p.dob_long(),
            p.mrn
        );
        spans.push(Span {
            trace_id: trace_id.to_vec(),
            span_id: render_id.to_vec(),
            parent_span_id: server_id.to_vec(),
            name: format!("render lab report for {name}"),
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

        let log = |at: u64, severity: SeverityNumber, text: &str, span: &[u8; 8], body: String| {
            LogRecord {
                time_unix_nano: start + at,
                observed_time_unix_nano: start + at,
                severity_number: severity as i32,
                severity_text: text.into(),
                body: Some(any(s(&body))),
                trace_id: trace_id.to_vec(),
                span_id: span.to_vec(),
                ..Default::default()
            }
        };
        // A message with PHI interpolated, as a developer debugging something would write it.
        let mut ready = log(
            175_000_000,
            SeverityNumber::Info,
            "INFO",
            &server_id,
            format!(
                "lab results ready for {name} (MRN {}), phone {}",
                p.mrn, p.phone
            ),
        );
        ready.event_name = "lab.results.ready".into();
        ready.attributes = vec![
            kv("patient.mrn", s(&p.mrn)),
            kv("patient.email", s(&p.email)),
            kv("lab.panel", s("CMP")),
        ];
        records.push(ready);
        let mut failed = log(
            165_000_000,
            SeverityNumber::Error,
            "ERROR",
            &render_id,
            error.clone(),
        );
        failed.attributes = vec![kv("exception.type", s("ConsentError"))];
        records.push(failed);
        // A whole object dumped as JSON, a common accident.
        records.push(log(
            120_000_000,
            SeverityNumber::Debug,
            "DEBUG",
            &server_id,
            format!(
                r#"loaded patient {{"name":"{name}","dob":"{}","ssn":"{}","address":"{}, {}","insurance":{{"member_id":"{}"}}}}"#,
                p.dob_us(),
                p.ssn,
                p.street,
                p.city,
                p.member_id
            ),
        ));
        records.push(log(
            178_000_000,
            SeverityNumber::Warn,
            "WARN",
            &server_id,
            format!(
                "eligibility check failed for member {} ({name}); reminder sent to {} at {}",
                p.member_id, p.email, p.phone
            ),
        ));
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
