mod hostile;

use std::io::Read;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cli::{environment, environment_number, environment_switch, fail, Flags};
use http::{Client, Headers, Url};
use otlp::Message;
use synth::telemetry::{array_value, key_value, map_value, severity, span_kind, status_code, string_value};
use synth::Patient;

const USAGE: &str = "generator [--endpoint URL] [--run-id HEX8] [--patients N] [--loop SECONDS] [--hostile]

Sends synthetic clinic telemetry with planted PHI over OTLP/HTTP. Each flag can also be set by
the environment: OTLP_ENDPOINT, RUN_ID, PATIENTS, LOOP_SECONDS, HOSTILE.";

const SEND_ATTEMPTS_WHILE_THE_RECEIVER_STARTS: u32 = 30;

struct Options {
    endpoint: String,
    run_id: Option<String>,
    patients: u32,
    loop_seconds: u64,
    hostile: bool,
}

impl Options {
    fn sends_once(&self) -> bool {
        self.loop_seconds == 0
    }
}

fn parse_options() -> Options {
    let mut options = Options {
        endpoint: environment("OTLP_ENDPOINT").unwrap_or_else(|| "http://localhost:4318".to_string()),
        run_id: environment("RUN_ID"),
        patients: environment_number("PATIENTS", 5),
        loop_seconds: environment_number("LOOP_SECONDS", 0),
        hostile: environment_switch("HOSTILE"),
    };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--endpoint" => options.endpoint = flags.value(&flag),
            "--run-id" => options.run_id = Some(flags.value(&flag)),
            "--patients" => options.patients = flags.number(&flag),
            "--loop" => options.loop_seconds = flags.number(&flag),
            "--hostile" => options.hostile = true,
            _ => flags.unknown(&flag),
        }
    }
    options
}

fn main() {
    let options = parse_options();
    let run = options.run_id.clone().unwrap_or_else(|| format!("{:08x}", random_u64() as u32));
    let Some(run_number) = synth::parse_run_id(&run) else { fail("the run id must be eight hex digits") };
    let url = Url::parse(&options.endpoint).unwrap_or_else(|error| fail(&error));
    let client = Client::new(&url, Duration::from_secs(30));
    let base_path = url.path.trim_end_matches('/').to_string();
    println!("run id {run}: service.instance.id run-{run}");

    let attempts = if options.sends_once() { SEND_ATTEMPTS_WHILE_THE_RECEIVER_STARTS } else { 1 };
    let mut batch_number = 0u64;
    loop {
        let mut batch = build_batch(&run, run_number, batch_number, options.patients);
        if options.hostile {
            batch.traces.extend_from_slice(&hostile::resource_spans(run_number, batch_number));
        }
        let mut sent = Err(String::new());
        for attempt in 1..=attempts {
            sent = post(&client, &format!("{base_path}/v1/traces"), &batch.traces)
                .and_then(|()| post(&client, &format!("{base_path}/v1/logs"), &batch.logs));
            if sent.is_ok() || attempt == attempts {
                break;
            }
            thread::sleep(Duration::from_secs(2));
        }
        match sent {
            Ok(()) => println!("batch {batch_number}: sent {} spans and {} log records", batch.span_count, batch.record_count),
            Err(error) if options.sends_once() => {
                eprintln!("batch {batch_number}: {error}");
                std::process::exit(1);
            }
            Err(error) => eprintln!("batch {batch_number}: {error}"),
        }
        if options.sends_once() {
            return;
        }
        batch_number += 1;
        thread::sleep(Duration::from_secs(options.loop_seconds));
    }
}

fn post(client: &Client, path: &str, body: &[u8]) -> Result<(), String> {
    let mut headers = Headers::new();
    headers.add("Content-Type", "application/x-protobuf");
    match client.send("POST", path, &headers, body) {
        Ok(response) if response.status / 100 == 2 => Ok(()),
        Ok(response) => Err(format!("POST {path}: {} {}", response.status, String::from_utf8_lossy(&response.body).trim())),
        Err(error) => Err(format!("POST {path}: {error}")),
    }
}

fn now_nanos() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos() as u64).unwrap_or(0)
}

struct Batch {
    traces: Vec<u8>,
    logs: Vec<u8>,
    span_count: usize,
    record_count: usize,
}

struct CodeLocation {
    file: &'static str,
    line: i64,
    function: &'static str,
}

struct PatientTrace {
    trace_id: Vec<u8>,
    server_id: Vec<u8>,
    database_id: Vec<u8>,
    render_id: Vec<u8>,
    start: u64,
}

impl PatientTrace {
    fn log_record(&self, offset: u64, severity_number: u64, severity_text: &str, span_id: &[u8], body: &str, code: CodeLocation) -> Message {
        let mut record = Message::new();
        record
            .fixed64(1, self.start + offset)
            .varint(2, severity_number)
            .string(3, severity_text)
            .message(5, &string_value(body))
            .bytes(9, &self.trace_id)
            .bytes(10, span_id)
            .fixed64(11, self.start + offset)
            .string_attribute(6, "code.file.path", code.file)
            .int_attribute(6, "code.line.number", code.line)
            .string_attribute(6, "code.function.name", code.function);
        record
    }

    fn server_span_with_phi_in_attributes(&self, patient: &Patient) -> Message {
        let mut status = Message::new();
        status.varint(3, status_code::OK);
        let record_number = &patient.medical_record_number;
        let address = format!("{}, {}", patient.street, patient.city_state_zip);
        let mut server = Message::new();
        server
            .bytes(1, &self.trace_id)
            .bytes(2, &self.server_id)
            .string(5, "GET /patients/{id}/labs")
            .varint(6, span_kind::SERVER)
            .fixed64(7, self.start)
            .fixed64(8, self.start + 180_000_000)
            .string_attribute(9, "http.request.method", "GET")
            .string_attribute(9, "http.route", "/patients/{id}/labs")
            .int_attribute(9, "http.response.status_code", 200)
            .string_attribute(9, "url.scheme", "https")
            .string_attribute(9, "url.path", &format!("/patients/{record_number}/labs"))
            .string_attribute(9, "url.query", &format!("dob={}&include=all", patient.birth_date_iso()))
            .string_attribute(9, "client.address", &patient.documentation_ip.to_string())
            .string_attribute(9, "user_agent.original", "ClinicPortal/4.2 (iPad)")
            .string_attribute(9, "enduser.id", &patient.email)
            .string_attribute(9, "patient.mrn", record_number)
            .string_attribute(9, "patient.name", &patient.full_name())
            .message(
                9,
                &key_value(
                    "patient",
                    &map_value(&[
                        key_value("mrn", &string_value(record_number)),
                        key_value("dob", &string_value(&patient.birth_date_iso())),
                        key_value("address", &string_value(&address)),
                    ]),
                ),
            )
            .message(9, &key_value("http.request.header.x-patient-id", &array_value(&[string_value(record_number)])))
            .message(15, &status);
        server
    }

    fn database_span_with_phi_in_query(&self, patient: &Patient) -> Message {
        let query = format!(
            "SELECT * FROM lab_results WHERE mrn = '{}' AND ssn = '{}'",
            patient.medical_record_number, patient.social_security_number
        );
        let mut database = Message::new();
        database
            .bytes(1, &self.trace_id)
            .bytes(2, &self.database_id)
            .bytes(4, &self.server_id)
            .string(5, "SELECT clinic.lab_results")
            .varint(6, span_kind::CLIENT)
            .fixed64(7, self.start + 20_000_000)
            .fixed64(8, self.start + 90_000_000)
            .string_attribute(9, "db.system.name", "postgresql")
            .string_attribute(9, "db.namespace", "clinic")
            .string_attribute(9, "db.operation.name", "SELECT")
            .string_attribute(9, "db.collection.name", "lab_results")
            .string_attribute(9, "db.query.text", &query);
        database
    }

    fn render_span_with_phi_in_name_event_and_status(&self, name: &str, error: &str) -> Message {
        let mut event = Message::new();
        event
            .fixed64(1, self.start + 160_000_000)
            .string(2, "exception")
            .string_attribute(3, "exception.type", "ConsentError")
            .string_attribute(3, "exception.message", error);
        let mut failed_status = Message::new();
        failed_status.string(2, error).varint(3, status_code::ERROR);
        let mut render = Message::new();
        render
            .bytes(1, &self.trace_id)
            .bytes(2, &self.render_id)
            .bytes(4, &self.server_id)
            .string(5, &format!("render lab report for {name}"))
            .varint(6, span_kind::INTERNAL)
            .fixed64(7, self.start + 100_000_000)
            .fixed64(8, self.start + 170_000_000)
            .message(11, &event)
            .message(15, &failed_status);
        render
    }
}

fn build_batch(run: &str, run_number: u32, batch_number: u64, patients: u32) -> Batch {
    let now = now_nanos();
    let mut spans = Vec::new();
    let mut records = Vec::new();

    for index in 0..patients {
        let patient = Patient::new(run_number, batch_number, index);
        let name = patient.full_name();
        let trace = PatientTrace {
            trace_id: random_bytes(16),
            server_id: random_bytes(8),
            database_id: random_bytes(8),
            render_id: random_bytes(8),
            start: now - 250_000_000 + index as u64 * 1_000_000,
        };
        let consent_error = format!("no consent on file for {name}, born {}, MRN {}", patient.birth_date_long(), patient.medical_record_number);

        spans.push(trace.server_span_with_phi_in_attributes(&patient));
        spans.push(trace.database_span_with_phi_in_query(&patient));
        spans.push(trace.render_span_with_phi_in_name_event_and_status(&name, &consent_error));

        let mut results_ready = trace.log_record(
            175_000_000,
            severity::INFO,
            "INFO",
            &trace.server_id,
            &format!("lab results ready for {name} (MRN {}), phone {}", patient.medical_record_number, patient.phone),
            CodeLocation { file: "clinic/labs/notify.py", line: 42, function: "notify_results_ready" },
        );
        results_ready
            .string(12, "lab.results.ready")
            .string_attribute(6, "patient.mrn", &patient.medical_record_number)
            .string_attribute(6, "patient.email", &patient.email)
            .string_attribute(6, "lab.panel", "CMP");
        records.push(results_ready);

        let mut render_failed = trace.log_record(
            165_000_000,
            severity::ERROR,
            "ERROR",
            &trace.render_id,
            &consent_error,
            CodeLocation { file: "clinic/labs/render.py", line: 118, function: "render_report" },
        );
        render_failed.string_attribute(6, "exception.type", "ConsentError");
        records.push(render_failed);

        let patient_as_json = format!(
            r#"loaded patient {{"name":"{name}","dob":"{}","ssn":"{}","address":"{}, {}","insurance":{{"member_id":"{}"}}}}"#,
            patient.birth_date_us(),
            patient.social_security_number,
            patient.street,
            patient.city_state_zip,
            patient.member_id
        );
        records.push(trace.log_record(
            120_000_000,
            severity::DEBUG,
            "DEBUG",
            &trace.server_id,
            &patient_as_json,
            CodeLocation { file: "clinic/patients/repository.py", line: 77, function: "load_patient" },
        ));

        records.push(trace.log_record(
            178_000_000,
            severity::WARN,
            "WARN",
            &trace.server_id,
            &format!("eligibility check failed for member {} ({name}); reminder sent to {} at {}", patient.member_id, patient.email, patient.phone),
            CodeLocation { file: "clinic/billing/eligibility.py", line: 203, function: "check_eligibility" },
        ));
    }

    let resource = resource(run);
    let mut scope = Message::new();
    scope.string(1, "qedact.generator").string(2, "0.2.0");
    Batch {
        traces: export_request(&resource, &scope, &spans),
        logs: export_request(&resource, &scope, &records),
        span_count: spans.len(),
        record_count: records.len(),
    }
}

fn export_request(resource: &Message, scope: &Message, items: &[Message]) -> Vec<u8> {
    let mut scoped_items = Message::new();
    scoped_items.message(1, scope);
    for item in items {
        scoped_items.message(2, item);
    }
    let mut resource_items = Message::new();
    resource_items.message(1, resource).message(2, &scoped_items);
    let mut request = Message::new();
    request.message(1, &resource_items);
    request.into_bytes()
}

pub(crate) fn resource(run: &str) -> Message {
    let mut resource = Message::new();
    resource
        .string_attribute(1, "service.name", "clinic-api")
        .string_attribute(1, "service.instance.id", &format!("run-{run}"))
        .string_attribute(1, "deployment.environment.name", "demo");
    resource
}

fn random_bytes(count: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; count];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes));
    if read.is_err() {
        let mut xorshift = now_nanos() | 1;
        for byte in bytes.iter_mut() {
            xorshift ^= xorshift << 13;
            xorshift ^= xorshift >> 7;
            xorshift ^= xorshift << 17;
            *byte = xorshift as u8;
        }
    }
    bytes
}

fn random_u64() -> u64 {
    let bytes = random_bytes(8);
    u64::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]])
}
