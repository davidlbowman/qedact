use std::sync::Mutex;
use std::time::Duration;

use grpc::{code, Call, Limits, Status};
use otlp::{Context, KeyRule, Signal, Visitor};

#[derive(Default)]
struct RequestCounts {
    texts: u64,
    keys: u64,
    spans: u64,
    logs: u64,
    metrics: u64,
    services: Vec<String>,
}

impl Visitor for RequestCounts {
    fn key_rule(&self, _: &str) -> KeyRule {
        KeyRule::Scan
    }
    fn visit_text(&mut self, context: &Context, field: &str, _: &str) -> Option<String> {
        self.texts += 1;
        match field {
            "span.name" => self.spans += 1,
            "log.body" => self.logs += 1,
            "metric.name" => self.metrics += 1,
            _ => {}
        }
        if !self.services.contains(&context.service) {
            self.services.push(context.service.clone());
        }
        None
    }
    fn visit_key(&mut self, _: &Context, _: &str, _: &str) -> Option<String> {
        self.keys += 1;
        None
    }
    fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
        None
    }
}

#[derive(Default)]
struct Totals {
    calls: u64,
    spans: u64,
    logs: u64,
    metrics: u64,
}

fn number_setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    settings::number(name, default).unwrap_or_else(|error| {
        eprintln!("echo_otlp: {error}");
        std::process::exit(2)
    })
}

fn signal_of(path: &str) -> Option<Signal> {
    match path {
        grpc::OTLP_TRACES => Some(Signal::Traces),
        grpc::OTLP_LOGS => Some(Signal::Logs),
        grpc::OTLP_METRICS => Some(Signal::Metrics),
        _ => None,
    }
}

fn main() {
    let listen = settings::text_or("ECHO_LISTEN", "127.0.0.1:19101");
    let connections: usize = number_setting("ECHO_CONNECTIONS", 64);
    let status_to_fail_with: Option<u32> = settings::text("ECHO_STATUS").map(|_| number_setting("ECHO_STATUS", 0));
    let delay = Duration::from_millis(number_setting("ECHO_DELAY_MS", 0));
    let idle = Duration::from_secs(number_setting("ECHO_IDLE_S", 120));
    let max_message_mib: usize = number_setting("ECHO_MAX_MIB", 64);
    let totals = Mutex::new(Totals::default());
    eprintln!("echo_otlp: listening on {listen}");
    let handler = |call: &Call| -> Result<Vec<u8>, Status> {
        let Some(signal) = signal_of(&call.path) else {
            return Err(Status::new(code::UNIMPLEMENTED, "not an OTLP export"));
        };
        let mut counts = RequestCounts::default();
        let canonical = match otlp::rewrite(signal, &call.message, &mut counts) {
            Ok(canonical) => canonical,
            Err(otlp::Error::Malformed(why)) => return Err(Status::new(code::INVALID_ARGUMENT, &format!("not OTLP: {why}"))),
            Err(otlp::Error::TooDeep) => return Err(Status::new(code::INVALID_ARGUMENT, "not OTLP: values nested too deeply")),
        };
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let mut totals = totals.lock().unwrap();
        totals.calls += 1;
        totals.spans += counts.spans;
        totals.logs += counts.logs;
        totals.metrics += counts.metrics;
        println!(
            "{{\"signal\":\"{signal}\",\"bytes\":{bytes},\"canonical_bytes\":{canonical_bytes},\"texts\":{texts},\"keys\":{keys},\"spans\":{spans},\"logs\":{logs},\"metrics\":{metrics},\"services\":\"{services}\",\"encoding\":\"{encoding}\",\"timeout_ms\":{timeout_ms},\"total_calls\":{total_calls},\"total_spans\":{total_spans},\"total_logs\":{total_logs},\"total_metrics\":{total_metrics}}}",
            signal = signal.name(),
            bytes = call.message.len(),
            canonical_bytes = canonical.len(),
            texts = counts.texts,
            keys = counts.keys,
            spans = counts.spans,
            logs = counts.logs,
            metrics = counts.metrics,
            services = counts.services.join(","),
            encoding = call.metadata("grpc-encoding").unwrap_or("identity"),
            timeout_ms = call.time_left().map_or(-1, |left| left.as_millis() as i64),
            total_calls = totals.calls,
            total_spans = totals.spans,
            total_logs = totals.logs,
            total_metrics = totals.metrics,
        );
        drop(totals);
        if let Some(status) = status_to_fail_with {
            return Err(Status::new(status, "echo_otlp was told to fail"));
        }
        Ok(otlp::encode_response(None))
    };
    if let Err(error) = grpc::serve(&listen, connections, Limits::new(max_message_mib << 20), idle, &grpc::OTLP_METHODS, handler) {
        eprintln!("echo_otlp: listen on {listen}: {error}");
        std::process::exit(2);
    }
}
