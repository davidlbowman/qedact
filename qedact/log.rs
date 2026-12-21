//! qedact's own log: one JSON object a line, on standard error.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// A field's value.
pub enum V<'a> {
    S(&'a str),
    N(u64),
    B(bool),
}

pub fn now_nanos() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

pub fn line(level: &str, message: &str, fields: &[(&str, V)]) {
    let mut out = String::new();
    out.push_str("{\"time_unix_ms\":");
    out.push_str(&(now_nanos() / 1_000_000).to_string());
    out.push_str(",\"level\":");
    json::write_string(&mut out, level);
    out.push_str(",\"message\":");
    json::write_string(&mut out, message);
    for (k, v) in fields {
        out.push(',');
        json::write_string(&mut out, k);
        out.push(':');
        match v {
            V::S(s) => json::write_string(&mut out, s),
            V::N(n) => out.push_str(&n.to_string()),
            V::B(b) => out.push_str(if *b { "true" } else { "false" }),
        }
    }
    out.push_str("}\n");
    let _ = std::io::stderr().write_all(out.as_bytes());
}

pub fn info(message: &str, fields: &[(&str, V)]) {
    line("info", message, fields)
}

pub fn warn(message: &str, fields: &[(&str, V)]) {
    line("warn", message, fields)
}

pub fn error(message: &str, fields: &[(&str, V)]) {
    line("error", message, fields)
}
