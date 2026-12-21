//! Scans text with the recognizers, for checks against Presidio and timing.
//!
//! `cli [--bench]` reads JSON strings from stdin, one per line, and prints for each a JSON array
//! of hits, `[start, end, entity, score, recognizer]` with byte offsets, sorted as Presidio's
//! oracle sorts them. `--bench` prints throughput instead.

use std::io::{BufRead, Write};
use std::time::Instant;

use patterns::{Hit, Recognizers};

fn main() {
    let bench = std::env::args().any(|a| a == "--bench");
    let started = Instant::now();
    let recognizers = Recognizers::new();
    let load_seconds = started.elapsed().as_secs_f64();
    let mut texts = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap_or_default();
        match json::parse(&line) {
            Ok(json::Value::String(text)) => texts.push(text),
            _ => {
                eprintln!("not a JSON string: {line}");
                std::process::exit(1);
            }
        }
    }
    if bench {
        run_bench(&recognizers, &texts, load_seconds);
        return;
    }
    let mut out = std::io::stdout().lock();
    for text in &texts {
        let mut hits = recognizers.scan(text);
        hits.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
        let items: Vec<String> = hits
            .iter()
            .map(|h| format!("[{}, {}, \"{}\", {}, \"{}\"]", h.start, h.end, h.entity, round(h.score), h.recognizer))
            .collect();
        let _ = writeln!(out, "[{}]", items.join(", "));
    }
}

/// The oracle's order: start, end, entity, score.
fn key(h: &Hit) -> (usize, usize, &'static str, f64) {
    (h.start, h.end, h.entity, h.score)
}

fn round(score: f64) -> f64 {
    (score * 1e6).round() / 1e6
}

fn run_bench(recognizers: &Recognizers, texts: &[String], load_seconds: f64) {
    let bytes: usize = texts.iter().map(|t| t.len()).sum();
    // One pass to compile the phone metadata that the texts need, then the timed passes.
    let mut hits = 0;
    for t in texts {
        hits += recognizers.scan(t).len();
    }
    let rounds = 5;
    let started = Instant::now();
    for _ in 0..rounds {
        for t in texts {
            hits += recognizers.scan(t).len();
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let mb = (bytes * rounds) as f64 / 1e6;
    println!(
        "load {:.3}s; {} texts, {} bytes, x{}: {:.3}s, {:.2} MB/s, {:.1} us/text ({} hits)",
        load_seconds,
        texts.len(),
        bytes,
        rounds,
        seconds,
        mb / seconds,
        seconds * 1e6 / (texts.len() * rounds) as f64,
        hits / (rounds + 1)
    );
}
