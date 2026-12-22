use std::io::{BufRead, Write};
use std::time::Instant;

use patterns::{Hit, Recognizers};

const BENCHMARK_ROUNDS: usize = 5;

fn main() {
    let benchmark = std::env::args().any(|argument| argument == "--bench");
    let beyond_presidio = std::env::args().any(|argument| argument == "--beyond-presidio");
    let started = Instant::now();
    let recognizers = if beyond_presidio { Recognizers::new() } else { Recognizers::presidio_only() };
    let load_seconds = started.elapsed().as_secs_f64();
    let texts = read_json_string_lines();
    if benchmark {
        run_benchmark(&recognizers, &texts, load_seconds);
        return;
    }
    let mut output = std::io::stdout().lock();
    for text in &texts {
        let mut hits = recognizers.scan(text);
        hits.sort_by(|left, right| sort_key(left).partial_cmp(&sort_key(right)).unwrap_or(std::cmp::Ordering::Equal));
        let hits: Vec<String> = hits
            .iter()
            .map(|hit| {
                format!("[{}, {}, \"{}\", {}, \"{}\"]", hit.start, hit.end, hit.entity, round_to_micro(hit.score), hit.recognizer)
            })
            .collect();
        let _ = writeln!(output, "[{}]", hits.join(", "));
    }
}

fn read_json_string_lines() -> Vec<String> {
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
    texts
}

fn sort_key<'a>(hit: &Hit<'a>) -> (usize, usize, &'a str, f64) {
    (hit.start, hit.end, hit.entity, hit.score)
}

fn round_to_micro(score: f64) -> f64 {
    (score * 1e6).round() / 1e6
}

fn run_benchmark(recognizers: &Recognizers, texts: &[String], load_seconds: f64) {
    let bytes: usize = texts.iter().map(|text| text.len()).sum();
    let mut hits = 0;
    for text in texts {
        hits += recognizers.scan(text).len();
    }
    let started = Instant::now();
    for _ in 0..BENCHMARK_ROUNDS {
        for text in texts {
            hits += recognizers.scan(text).len();
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let megabytes = (bytes * BENCHMARK_ROUNDS) as f64 / 1e6;
    println!(
        "load {:.3}s; {} texts, {} bytes, x{}: {:.3}s, {:.2} MB/s, {:.1} us/text ({} hits)",
        load_seconds,
        texts.len(),
        bytes,
        BENCHMARK_ROUNDS,
        seconds,
        megabytes / seconds,
        seconds * 1e6 / (texts.len() * BENCHMARK_ROUNDS) as f64,
        hits / (BENCHMARK_ROUNDS + 1)
    );
}
