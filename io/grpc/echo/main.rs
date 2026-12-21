//! echo_otlp: serves OTLP/gRPC's three Export methods, reads each request with otlp's walker, and
//! prints a line of what it held. For trying real clients, such as telemetrygen or a Collector,
//! against the gRPC server.
//!
//! Settings, from the environment:
//!   ECHO_LISTEN        the address to listen on (127.0.0.1:19101)
//!   ECHO_CONNECTIONS   connections served at once (64)
//!   ECHO_STATUS        a gRPC status code to fail every call with, to see what clients do
//!   ECHO_DELAY_MS      how long each call takes (0)
//!   ECHO_IDLE_S        seconds before an idle connection is closed (120)
//!   ECHO_MAX_MIB       the largest request message (64)

use std::sync::Mutex;
use std::time::Duration;

use grpc::{code, Call, Limits, Status};
use otlp::{Context, KeyRule, Signal, Visitor};

/// Counts what a request holds: its texts by field, its keys, and its distinct services.
#[derive(Default)]
struct Count {
    texts: u64,
    keys: u64,
    spans: u64,
    logs: u64,
    metrics: u64,
    services: Vec<String>,
}

impl Visitor for Count {
    fn key_rule(&self, _: &str) -> KeyRule {
        KeyRule::Scan
    }
    fn visit_text(&mut self, ctx: &Context, field: &str, _: &str) -> Option<String> {
        self.texts += 1;
        match field {
            "span.name" => self.spans += 1,
            "log.body" => self.logs += 1,
            "metric.name" => self.metrics += 1,
            _ => {}
        }
        if !self.services.contains(&ctx.service) {
            self.services.push(ctx.service.clone());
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

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

fn main() {
    let listen = setting("ECHO_LISTEN", "127.0.0.1:19101");
    let connections: usize = setting("ECHO_CONNECTIONS", "64").parse().unwrap_or(64);
    let fail: Option<u32> = setting("ECHO_STATUS", "").parse().ok();
    let delay = Duration::from_millis(setting("ECHO_DELAY_MS", "0").parse().unwrap_or(0));
    let idle = Duration::from_secs(setting("ECHO_IDLE_S", "120").parse().unwrap_or(120));
    let max: usize = setting("ECHO_MAX_MIB", "64").parse().unwrap_or(64);
    let totals = Mutex::new(Totals::default());
    eprintln!("echo_otlp: listening on {listen}");
    let handler = |call: &Call| -> Result<Vec<u8>, Status> {
        let signal = match call.path.as_str() {
            grpc::OTLP_TRACES => Signal::Traces,
            grpc::OTLP_LOGS => Signal::Logs,
            grpc::OTLP_METRICS => Signal::Metrics,
            _ => return Err(Status::new(code::UNIMPLEMENTED, "not an OTLP export")),
        };
        let mut count = Count::default();
        let rewritten = match otlp::rewrite(signal, &call.message, &mut count) {
            Ok(r) => r,
            Err(otlp::Error::Malformed(why)) => return Err(Status::new(code::INVALID_ARGUMENT, &format!("not OTLP: {why}"))),
            Err(otlp::Error::TooDeep) => return Err(Status::new(code::INVALID_ARGUMENT, "not OTLP: values nested too deeply")),
        };
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let mut t = totals.lock().unwrap();
        t.calls += 1;
        t.spans += count.spans;
        t.logs += count.logs;
        t.metrics += count.metrics;
        println!(
            "{{\"signal\":\"{}\",\"bytes\":{},\"canonical_bytes\":{},\"texts\":{},\"keys\":{},\"spans\":{},\"logs\":{},\"metrics\":{},\"services\":\"{}\",\"encoding\":\"{}\",\"timeout_ms\":{},\"total_calls\":{},\"total_spans\":{},\"total_logs\":{},\"total_metrics\":{}}}",
            signal.name(),
            call.message.len(),
            rewritten.len(),
            count.texts,
            count.keys,
            count.spans,
            count.logs,
            count.metrics,
            count.services.join(","),
            call.metadata("grpc-encoding").unwrap_or("identity"),
            call.time_left().map_or(-1, |d| d.as_millis() as i64),
            t.calls,
            t.spans,
            t.logs,
            t.metrics,
        );
        drop(t);
        if let Some(c) = fail {
            return Err(Status::new(c, "echo_otlp was told to fail"));
        }
        Ok(otlp::encode_response(None))
    };
    if let Err(e) = grpc::serve(&listen, connections, Limits::new(max << 20), idle, &grpc::OTLP_METHODS, handler) {
        eprintln!("echo_otlp: listen on {listen}: {e}");
        std::process::exit(2);
    }
}
