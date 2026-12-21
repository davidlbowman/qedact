//! Load tests for qedact, on synthetic telemetry of a busy clinic's backend (see `traffic.rs`).
//!
//! - `engine` runs the detector in this process, one batch per request as qedact batches them,
//!   and reports texts per second.
//! - `http` posts OTLP/HTTP protobuf to a running qedact from N connections at once, and reports
//!   requests and texts per second, and latency.
//! - `sink` answers 200 to everything, as qedact's upstream.
//! - `dump` prints each request's texts, as JSON strings one per line.

mod collect;
mod traffic;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use engine::{Detector, Policy};
use http::{Client, Headers, Limits, Response, Url};
use otlp::Signal;
use traffic::{Rates, Traffic, DEFAULT_RATES};

const USAGE: &str = "loadtest MODE [flags]

Modes:
  engine   the detector in this process, a batch per request
  http     POST to a running qedact at --url
  sink     answer 200 to everything, on --listen
  dump     print each request's texts as JSON lines

Flags:
  --requests N      requests measured (engine 300, http 300, dump 100)
  --warmup N        requests sent first and not measured (100)
  --items N         spans or log records per request (100)
  --concurrency N   requests at once (1 for engine, 8 for http)
  --seed N          the traffic's seed (1)
  --log-phi P       the share of log messages with PHI in them (0.03)
  --span-phi P      the share of traces with PHI in them (0.01)
  --policy FILE     the policy, for engine and dump (qedact/qedact.toml)
  --models DIR      the models, for engine (models)
  --patterns-only   engine: no models
  --cache N         engine: texts the detector caches (100000)
  --url URL         http: qedact's address, as http://127.0.0.1:19318
  --listen ADDR     sink: the address to listen on (127.0.0.1:19400)";

struct Args {
    mode: String,
    requests: Option<usize>,
    warmup: usize,
    items: usize,
    concurrency: Option<usize>,
    seed: u64,
    rates: Rates,
    policy: String,
    models: String,
    patterns_only: bool,
    cache: usize,
    url: String,
    listen: String,
}

fn fail(message: &str) -> ! {
    eprintln!("loadtest: {message}");
    std::process::exit(2)
}

fn args() -> Args {
    let mut it = std::env::args().skip(1);
    let mode = it.next().unwrap_or_else(|| fail(USAGE));
    let mut a = Args {
        mode,
        requests: None,
        warmup: 100,
        items: 100,
        concurrency: None,
        seed: 1,
        rates: DEFAULT_RATES,
        policy: "qedact/qedact.toml".to_string(),
        models: "models".to_string(),
        patterns_only: false,
        cache: 100_000,
        url: "http://127.0.0.1:19318".to_string(),
        listen: "127.0.0.1:19400".to_string(),
    };
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        let number = |v: String| v.parse::<usize>().unwrap_or_else(|_| fail(&format!("{v} isn't a whole number")));
        let share = |v: String| v.parse::<f64>().unwrap_or_else(|_| fail(&format!("{v} isn't a number")));
        match flag.as_str() {
            "--requests" => a.requests = Some(number(value())),
            "--warmup" => a.warmup = number(value()),
            "--items" => a.items = number(value()),
            "--concurrency" => a.concurrency = Some(number(value()).max(1)),
            "--seed" => a.seed = number(value()) as u64,
            "--log-phi" => a.rates.log_phi = share(value()),
            "--span-phi" => a.rates.span_phi = share(value()),
            "--policy" => a.policy = value(),
            "--models" => a.models = value(),
            "--patterns-only" => a.patterns_only = true,
            "--cache" => a.cache = number(value()),
            "--url" => a.url = value(),
            "--listen" => a.listen = value(),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => fail(&format!("unknown flag {flag}\n\n{USAGE}")),
        }
    }
    a
}

fn main() {
    let a = args();
    match a.mode.as_str() {
        "engine" => engine(&a),
        "http" => http_mode(&a),
        "sink" => sink(&a),
        "dump" => dump(&a),
        "-h" | "--help" => println!("{USAGE}"),
        other => fail(&format!("unknown mode {other}\n\n{USAGE}")),
    }
}

fn policy(a: &Args) -> Policy {
    let text = std::fs::read_to_string(&a.policy).unwrap_or_else(|e| fail(&format!("{}: {e}", a.policy)));
    Policy::parse(&text).unwrap_or_else(|e| fail(&format!("{}: {e}", a.policy)))
}

fn requests(a: &Args, count: usize) -> Vec<(Signal, Vec<u8>)> {
    let mut t = Traffic::new(a.seed, a.rates);
    (0..count).map(|_| t.request(a.items)).collect()
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg").map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// The `p`th percentile of sorted durations, in milliseconds.
fn percentile(sorted: &[Duration], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[at.min(sorted.len() - 1)].as_secs_f64() * 1000.0
}

fn dump(a: &Args) {
    let policy = policy(a);
    for (signal, body) in requests(a, a.requests.unwrap_or(100)) {
        for text in collect::texts(&policy, signal, &body).unwrap_or_else(|e| fail(&e)) {
            let mut line = String::new();
            json::write_string(&mut line, &text);
            println!("{line}");
        }
    }
}

fn engine(a: &Args) {
    let policy = policy(a);
    let loading = Instant::now();
    let detector = if a.patterns_only { Detector::patterns_only(a.cache) } else { Detector::new(&policy, &a.models, a.cache).unwrap_or_else(|e| fail(&e)) };
    let loaded = loading.elapsed();
    let measured = a.requests.unwrap_or(300);
    let all = requests(a, a.warmup + measured);
    let walking = Instant::now();
    let batches: Vec<Vec<String>> = all.iter().map(|(signal, body)| collect::texts(&policy, *signal, body).unwrap_or_else(|e| fail(&e))).collect();
    let walk = walking.elapsed();
    let concurrency = a.concurrency.unwrap_or(1);
    println!(
        "engine: {} requests of {} items, warmup {}, concurrency {}, models {}, loaded in {:.1} s; load average {}",
        measured,
        a.items,
        a.warmup,
        concurrency,
        detector.model_names().join(","),
        loaded.as_secs_f64(),
        load_average()
    );
    let run = |batches: &[Vec<String>]| -> (Duration, Vec<Duration>, engine::Stats) {
        let next = AtomicUsize::new(0);
        let latencies = Mutex::new(Vec::new());
        let totals = Mutex::new(engine::Stats::default());
        let started = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..concurrency {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= batches.len() {
                        break;
                    }
                    let t = Instant::now();
                    let (_, stats) = detector.analyze(&batches[i], &policy);
                    let took = t.elapsed();
                    latencies.lock().unwrap().push(took);
                    add_stats(&mut totals.lock().unwrap(), &stats);
                });
            }
        });
        let wall = started.elapsed();
        let mut l = latencies.into_inner().unwrap();
        l.sort();
        (wall, l, totals.into_inner().unwrap())
    };
    let (warm_wall, _, warm_stats) = run(&batches[..a.warmup.min(batches.len())]);
    println!("warmup: {:.2} s, {} analyzed", warm_wall.as_secs_f64(), warm_stats.analyzed);
    let (wall, latencies, stats) = run(&batches[a.warmup.min(batches.len())..]);
    let texts: usize = batches[a.warmup.min(batches.len())..].iter().map(|b| b.len()).sum();
    let secs = wall.as_secs_f64();
    let walk_per = walk.as_secs_f64() * 1000.0 / batches.len().max(1) as f64;
    println!("requests: {measured} in {secs:.2} s, {:.1} requests/s", measured as f64 / secs);
    println!("texts: {texts}, {:.0} texts/s; {:.1} texts per request", texts as f64 / secs, texts as f64 / measured.max(1) as f64);
    println!("{}", describe(&stats));
    println!(
        "latency per request: p50 {:.1} ms, p99 {:.1} ms, max {:.1} ms; collecting texts took {walk_per:.2} ms per request",
        percentile(&latencies, 0.5),
        percentile(&latencies, 0.99),
        percentile(&latencies, 1.0)
    );
    println!("load average after: {}", load_average());
}

fn add_stats(to: &mut engine::Stats, s: &engine::Stats) {
    to.cached += s.cached;
    to.analyzed += s.analyzed;
    to.elapsed += s.elapsed;
    to.read_by_models += s.read_by_models;
    to.reused_from_template += s.reused_from_template;
    to.skipped_by_gate += s.skipped_by_gate;
}

fn describe(s: &engine::Stats) -> String {
    format!(
        "detector: {} cached, {} analyzed; of those, the models read {}, {} took a template's answer, {} passed the gate",
        s.cached, s.analyzed, s.read_by_models, s.reused_from_template, s.skipped_by_gate
    )
}

fn http_mode(a: &Args) {
    let url = Url::parse(&a.url).unwrap_or_else(|e| fail(&e));
    let measured = a.requests.unwrap_or(300);
    let all = requests(a, a.warmup + measured);
    let policy = policy(a);
    let texts: usize = all[a.warmup.min(all.len())..].iter().map(|(s, b)| collect::texts(&policy, *s, b).map(|t| t.len()).unwrap_or(0)).sum();
    let concurrency = a.concurrency.unwrap_or(8);
    let base = url.path.trim_end_matches('/').to_string();
    println!("http: {} requests of {} items to {}, warmup {}, concurrency {}; load average {}", measured, a.items, a.url, a.warmup, concurrency, load_average());
    let run = |batch: &[(Signal, Vec<u8>)]| -> (Duration, Vec<Duration>, usize) {
        let next = AtomicUsize::new(0);
        let latencies = Mutex::new(Vec::new());
        let failures = AtomicUsize::new(0);
        let started = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..concurrency {
                scope.spawn(|| {
                    let client = Client::new(&url, Duration::from_secs(300));
                    let mut headers = Headers::new();
                    headers.add("Content-Type", "application/x-protobuf");
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= batch.len() {
                            break;
                        }
                        let (signal, body) = &batch[i];
                        let t = Instant::now();
                        let ok = match client.send("POST", &format!("{base}/v1/{}", signal.name()), &headers, body) {
                            Ok(r) => r.status / 100 == 2,
                            Err(_) => false,
                        };
                        latencies.lock().unwrap().push(t.elapsed());
                        if !ok {
                            failures.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let wall = started.elapsed();
        let mut l = latencies.into_inner().unwrap();
        l.sort();
        (wall, l, failures.into_inner())
    };
    let (warm_wall, _, warm_failed) = run(&all[..a.warmup.min(all.len())]);
    println!("warmup: {:.2} s, {} failed", warm_wall.as_secs_f64(), warm_failed);
    let (wall, latencies, failed) = run(&all[a.warmup.min(all.len())..]);
    let secs = wall.as_secs_f64();
    println!("requests: {measured} in {secs:.2} s, {:.1} requests/s, {failed} failed", measured as f64 / secs);
    println!("texts: {texts}, {:.0} texts/s", texts as f64 / secs);
    println!(
        "latency: p50 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
        percentile(&latencies, 0.5),
        percentile(&latencies, 0.99),
        percentile(&latencies, 1.0)
    );
    println!("load average after: {}", load_average());
}

fn sink(a: &Args) {
    println!("sink: answering 200 on {}", a.listen);
    let served = http::serve(&a.listen, 16, Limits::default(), Duration::from_secs(120), |_| Response::new(200, "application/x-protobuf", Vec::new()));
    if let Err(e) = served {
        fail(&format!("listen on {}: {e}", a.listen));
    }
}
