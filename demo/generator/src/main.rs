//! Sends OTLP/HTTP traces and logs that look like a clinic's, with synthetic PHI logged the ways
//! it gets logged by accident: in log messages, error text, JSON dumps, SQL, URLs, span names and
//! attributes.
//!
//! The patients come from the `synth` crate, a pure function of the run id, so `leakcheck` can
//! rebuild every planted value and search the backend for it. The resource attribute
//! `service.instance.id` is `run-<run id>`, so `leakcheck` can find the run's data.
//!
//! The messages are written field by field, not through an OTel SDK, so that PHI can be put
//! wherever real instrumentation sometimes puts it.

mod hostile;

use std::io::Read;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::{Client, Headers, Url};
use otlp::Message;
use synth::Patient;

const USAGE: &str = "generator [--endpoint URL] [--run-id HEX8] [--patients N] [--loop SECONDS] [--hostile]

Sends synthetic clinic telemetry with planted PHI over OTLP/HTTP. Each flag can also be set by
the environment: OTLP_ENDPOINT, RUN_ID, PATIENTS, LOOP_SECONDS, HOSTILE.";

struct Args {
    endpoint: String,
    run_id: Option<String>,
    patients: u32,
    loop_seconds: u64,
    hostile: bool,
}

fn args() -> Args {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let mut a = Args {
        endpoint: env("OTLP_ENDPOINT").unwrap_or_else(|| "http://localhost:4318".to_string()),
        run_id: env("RUN_ID"),
        patients: env("PATIENTS").and_then(|v| v.parse().ok()).unwrap_or(5),
        loop_seconds: env("LOOP_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(0),
        hostile: env("HOSTILE").map_or(false, |v| v != "0" && v != "false"),
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--endpoint" => a.endpoint = value(),
            "--run-id" => a.run_id = Some(value()),
            "--patients" => a.patients = value().parse().unwrap_or_else(|_| fail("--patients takes a number")),
            "--loop" => a.loop_seconds = value().parse().unwrap_or_else(|_| fail("--loop takes seconds")),
            "--hostile" => a.hostile = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => fail(&format!("unknown flag {flag}\n\n{USAGE}")),
        }
    }
    a
}

fn fail(message: &str) -> ! {
    eprintln!("generator: {message}");
    std::process::exit(2)
}

fn main() {
    let args = args();
    let run = args.run_id.clone().unwrap_or_else(|| format!("{:08x}", random() as u32));
    let run_bits = if run.len() == 8 { u32::from_str_radix(&run, 16).ok() } else { None };
    let Some(run_bits) = run_bits else { fail("the run id must be eight hex digits") };
    let url = Url::parse(&args.endpoint).unwrap_or_else(|e| fail(&e));
    let client = Client::new(&url, Duration::from_secs(30));
    let base = url.path.trim_end_matches('/').to_string();
    println!("run id {run}: service.instance.id run-{run}");

    let mut batch = 0u64;
    loop {
        let (mut traces, logs, spans, records) = build_batch(&run, run_bits, batch, args.patients);
        if args.hostile {
            traces.extend_from_slice(&hostile::resource_spans(run_bits, batch));
        }
        // A one-shot run may start before the receiver is up, so it retries for a while.
        let attempts = if args.loop_seconds == 0 { 30 } else { 1 };
        let mut sent = Err(String::new());
        for attempt in 1..=attempts {
            sent = post(&client, &format!("{base}/v1/traces"), &traces).and_then(|()| post(&client, &format!("{base}/v1/logs"), &logs));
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

fn post(client: &Client, path: &str, body: &[u8]) -> Result<(), String> {
    let mut headers = Headers::new();
    headers.add("Content-Type", "application/x-protobuf");
    match client.send("POST", path, &headers, body) {
        Ok(r) if r.status / 100 == 2 => Ok(()),
        Ok(r) => Err(format!("POST {path}: {} {}", r.status, String::from_utf8_lossy(&r.body).trim())),
        Err(e) => Err(format!("POST {path}: {e}")),
    }
}

fn now_nanos() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

// Span kinds, status codes and severities, from opentelemetry/proto.
const SERVER: u64 = 2;
const CLIENT: u64 = 3;
const INTERNAL: u64 = 1;
const OK: u64 = 1;
const ERROR: u64 = 2;

/// A string `AnyValue`.
fn s(text: &str) -> Message {
    let mut v = Message::new();
    v.string(1, text);
    v
}

/// A `KeyValue` of any value.
fn kv(key: &str, value: &Message) -> Message {
    let mut m = Message::new();
    m.string(1, key).message(2, value);
    m
}

/// An `AnyValue` that is a map.
fn map(pairs: &[Message]) -> Message {
    let mut list = Message::new();
    for p in pairs {
        list.message(1, p);
    }
    let mut v = Message::new();
    v.message(6, &list);
    v
}

/// An `AnyValue` that is an array.
fn array(items: &[Message]) -> Message {
    let mut list = Message::new();
    for i in items {
        list.message(1, i);
    }
    let mut v = Message::new();
    v.message(5, &list);
    v
}

/// The traces and the logs of one batch, and how many spans and records they hold.
fn build_batch(run: &str, run_bits: u32, batch: u64, patients: u32) -> (Vec<u8>, Vec<u8>, usize, usize) {
    let now = now_nanos();
    let mut spans = Vec::new();
    let mut records = Vec::new();

    for index in 0..patients {
        let p = Patient::new(run_bits, batch, index);
        let name = p.name();
        let trace_id = random_bytes(16);
        let (server_id, db_id, render_id) = (random_bytes(8), random_bytes(8), random_bytes(8));
        let start = now - 250_000_000 + index as u64 * 1_000_000;

        // A well-instrumented server span, whose attributes still hold PHI.
        let mut status = Message::new();
        status.varint(3, OK);
        let mut server = Message::new();
        server
            .bytes(1, &trace_id)
            .bytes(2, &server_id)
            .string(5, "GET /patients/{id}/labs")
            .varint(6, SERVER)
            .fixed64(7, start)
            .fixed64(8, start + 180_000_000)
            .string_attribute(9, "http.request.method", "GET")
            .string_attribute(9, "http.route", "/patients/{id}/labs")
            .int_attribute(9, "http.response.status_code", 200)
            .string_attribute(9, "url.scheme", "https")
            .string_attribute(9, "url.path", &format!("/patients/{}/labs", p.mrn))
            .string_attribute(9, "url.query", &format!("dob={}&include=all", p.dob_iso()))
            .string_attribute(9, "client.address", &p.ip.to_string())
            .string_attribute(9, "user_agent.original", "ClinicPortal/4.2 (iPad)")
            .string_attribute(9, "enduser.id", &p.email)
            .string_attribute(9, "patient.mrn", &p.mrn)
            .string_attribute(9, "patient.name", &name)
            // PHI nested in a map, and in an array.
            .message(
                9,
                &kv(
                    "patient",
                    &map(&[kv("mrn", &s(&p.mrn)), kv("dob", &s(&p.dob_iso())), kv("address", &s(&format!("{}, {}", p.street, p.city)))]),
                ),
            )
            .message(9, &kv("http.request.header.x-patient-id", &array(&[s(&p.mrn)])))
            .message(15, &status);
        spans.push(server);

        // A database span whose query text holds PHI.
        let mut db = Message::new();
        db.bytes(1, &trace_id)
            .bytes(2, &db_id)
            .bytes(4, &server_id)
            .string(5, "SELECT clinic.lab_results")
            .varint(6, CLIENT)
            .fixed64(7, start + 20_000_000)
            .fixed64(8, start + 90_000_000)
            .string_attribute(9, "db.system.name", "postgresql")
            .string_attribute(9, "db.namespace", "clinic")
            .string_attribute(9, "db.operation.name", "SELECT")
            .string_attribute(9, "db.collection.name", "lab_results")
            .string_attribute(9, "db.query.text", &format!("SELECT * FROM lab_results WHERE mrn = '{}' AND ssn = '{}'", p.mrn, p.ssn));
        spans.push(db);

        // Sloppy instrumentation: PHI in the span's name, an event and its status.
        let error = format!("no consent on file for {name}, born {}, MRN {}", p.dob_long(), p.mrn);
        let mut event = Message::new();
        event
            .fixed64(1, start + 160_000_000)
            .string(2, "exception")
            .string_attribute(3, "exception.type", "ConsentError")
            .string_attribute(3, "exception.message", &error);
        let mut failed_status = Message::new();
        failed_status.string(2, &error).varint(3, ERROR);
        let mut render = Message::new();
        render
            .bytes(1, &trace_id)
            .bytes(2, &render_id)
            .bytes(4, &server_id)
            .string(5, &format!("render lab report for {name}"))
            .varint(6, INTERNAL)
            .fixed64(7, start + 100_000_000)
            .fixed64(8, start + 170_000_000)
            .message(11, &event)
            .message(15, &failed_status);
        spans.push(render);

        // Each record says where in the code it was logged, as OTel's logging bridges do.
        let log = |at: u64, severity: u64, text: &str, span: &[u8], body: &str, code: (&str, i64, &str)| {
            let mut r = Message::new();
            r.fixed64(1, start + at)
                .varint(2, severity)
                .string(3, text)
                .message(5, &s(body))
                .bytes(9, &trace_id)
                .bytes(10, span)
                .fixed64(11, start + at)
                .string_attribute(6, "code.file.path", code.0)
                .int_attribute(6, "code.line.number", code.1)
                .string_attribute(6, "code.function.name", code.2);
            r
        };
        // A message with PHI interpolated, as a developer debugging something would write it.
        let mut ready = log(175_000_000, 9, "INFO", &server_id, &format!("lab results ready for {name} (MRN {}), phone {}", p.mrn, p.phone), ("clinic/labs/notify.py", 42, "notify_results_ready"));
        ready
            .string(12, "lab.results.ready")
            .string_attribute(6, "patient.mrn", &p.mrn)
            .string_attribute(6, "patient.email", &p.email)
            .string_attribute(6, "lab.panel", "CMP");
        records.push(ready);
        let mut failed = log(165_000_000, 17, "ERROR", &render_id, &error, ("clinic/labs/render.py", 118, "render_report"));
        failed.string_attribute(6, "exception.type", "ConsentError");
        records.push(failed);
        // A whole object dumped as JSON, a common accident.
        records.push(log(
            120_000_000,
            5,
            "DEBUG",
            &server_id,
            &format!(
                r#"loaded patient {{"name":"{name}","dob":"{}","ssn":"{}","address":"{}, {}","insurance":{{"member_id":"{}"}}}}"#,
                p.dob_us(),
                p.ssn,
                p.street,
                p.city,
                p.member_id
            ),
            ("clinic/patients/repository.py", 77, "load_patient"),
        ));
        records.push(log(
            178_000_000,
            13,
            "WARN",
            &server_id,
            &format!("eligibility check failed for member {} ({name}); reminder sent to {} at {}", p.member_id, p.email, p.phone),
            ("clinic/billing/eligibility.py", 203, "check_eligibility"),
        ));
    }

    let resource = resource(run);
    let mut scope = Message::new();
    scope.string(1, "qedact.generator").string(2, "0.2.0");

    let mut scope_spans = Message::new();
    scope_spans.message(1, &scope);
    for span in &spans {
        scope_spans.message(2, span);
    }
    let mut resource_spans = Message::new();
    resource_spans.message(1, &resource).message(2, &scope_spans);
    let mut traces = Message::new();
    traces.message(1, &resource_spans);

    let mut scope_logs = Message::new();
    scope_logs.message(1, &scope);
    for record in &records {
        scope_logs.message(2, record);
    }
    let mut resource_logs = Message::new();
    resource_logs.message(1, &resource).message(2, &scope_logs);
    let mut logs = Message::new();
    logs.message(1, &resource_logs);

    (traces.into_bytes(), logs.into_bytes(), spans.len(), records.len())
}

pub(crate) fn resource(run: &str) -> Message {
    let mut r = Message::new();
    r.string_attribute(1, "service.name", "clinic-api")
        .string_attribute(1, "service.instance.id", &format!("run-{run}"))
        .string_attribute(1, "deployment.environment.name", "demo");
    r
}

/// Random bytes from the kernel, for trace ids and run ids. Test data, not cryptography.
fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut out));
    if read.is_err() {
        let mut x = now_nanos() | 1;
        for b in out.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        }
    }
    out
}

fn random() -> u64 {
    let b = random_bytes(8);
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
