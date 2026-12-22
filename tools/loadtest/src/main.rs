mod traffic;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use cli::{fail, read_file, Flags};
use engine::{Detector, Policy, Stats};
use http::{Client, Headers, Limits, Response, Url};
use otlp::Signal;
use traffic::{PhiRates, Traffic, DEFAULT_PHI_RATES};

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
  --policy FILE     the policy, for engine and dump (apps/qedact/qedact.toml)
  --models DIR      the models, for engine (models)
  --patterns-only   engine: no models
  --cache N         engine: texts the detector caches (100000)
  --url URL         http: qedact's address, as http://127.0.0.1:19318
  --listen ADDR     sink: the address to listen on (127.0.0.1:19400)";

struct Options {
    mode: String,
    requests: Option<usize>,
    warmup: usize,
    items: usize,
    concurrency: Option<usize>,
    seed: u64,
    phi_rates: PhiRates,
    policy: String,
    models: String,
    patterns_only: bool,
    cache: usize,
    url: String,
    listen: String,
}

impl Options {
    fn measured_requests(&self, default: usize) -> usize {
        self.requests.unwrap_or(default)
    }
}

fn parse_options() -> Options {
    let mut flags = Flags::new(USAGE);
    let mut options = Options {
        mode: flags.positional(),
        requests: None,
        warmup: 100,
        items: 100,
        concurrency: None,
        seed: 1,
        phi_rates: DEFAULT_PHI_RATES,
        policy: "apps/qedact/qedact.toml".to_string(),
        models: "models".to_string(),
        patterns_only: false,
        cache: 100_000,
        url: "http://127.0.0.1:19318".to_string(),
        listen: "127.0.0.1:19400".to_string(),
    };
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--requests" => options.requests = Some(flags.number(&flag)),
            "--warmup" => options.warmup = flags.number(&flag),
            "--items" => options.items = flags.number(&flag),
            "--concurrency" => options.concurrency = Some(flags.number::<usize>(&flag).max(1)),
            "--seed" => options.seed = flags.number(&flag),
            "--log-phi" => options.phi_rates.log_message_share = flags.number(&flag),
            "--span-phi" => options.phi_rates.trace_share = flags.number(&flag),
            "--policy" => options.policy = flags.value(&flag),
            "--models" => options.models = flags.value(&flag),
            "--patterns-only" => options.patterns_only = true,
            "--cache" => options.cache = flags.number(&flag),
            "--url" => options.url = flags.value(&flag),
            "--listen" => options.listen = flags.value(&flag),
            _ => flags.unknown(&flag),
        }
    }
    options
}

fn main() {
    let options = parse_options();
    match options.mode.as_str() {
        "engine" => run_engine(&options),
        "http" => run_http(&options),
        "sink" => run_sink(&options),
        "dump" => run_dump(&options),
        "-h" | "--help" => println!("{USAGE}"),
        other => fail(&format!("unknown mode {other}\n\n{USAGE}")),
    }
}

fn load_policy(options: &Options) -> Policy {
    Policy::parse(&read_file(&options.policy)).unwrap_or_else(|error| fail(&format!("{}: {error}", options.policy)))
}

fn generate_requests(options: &Options, count: usize) -> Vec<(Signal, Vec<u8>)> {
    let mut traffic = Traffic::new(options.seed, options.phi_rates);
    (0..count).map(|_| traffic.request(options.items)).collect()
}

fn texts_of(policy: &Policy, signal: Signal, body: &[u8]) -> Vec<String> {
    otlp_redaction::collect_texts(policy, signal, body).unwrap_or_else(|error| fail(&format!("{error:?}")))
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|averages| averages.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn percentile_milliseconds(sorted: &[Duration], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() as f64 - 1.0) * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)].as_secs_f64() * 1000.0
}

fn latency_summary(sorted: &[Duration]) -> String {
    format!(
        "p50 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
        percentile_milliseconds(sorted, 0.5),
        percentile_milliseconds(sorted, 0.99),
        percentile_milliseconds(sorted, 1.0)
    )
}

struct Run<T> {
    wall_time: Duration,
    sorted_latencies: Vec<Duration>,
    outcome: T,
}

fn run_concurrently<Item: Sync, Outcome: Default + Send, Worker: Sync + Fn() -> State, State>(
    items: &[Item],
    concurrency: usize,
    new_worker_state: &Worker,
    handle: &(dyn Fn(&mut State, &Item, &Mutex<Outcome>) + Sync),
) -> Run<Outcome> {
    let next = AtomicUsize::new(0);
    let latencies = Mutex::new(Vec::new());
    let outcome = Mutex::new(Outcome::default());
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..concurrency {
            scope.spawn(|| {
                let mut state = new_worker_state();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= items.len() {
                        break;
                    }
                    let item_started = Instant::now();
                    handle(&mut state, &items[index], &outcome);
                    latencies.lock().unwrap().push(item_started.elapsed());
                }
            });
        }
    });
    let wall_time = started.elapsed();
    let mut sorted_latencies = latencies.into_inner().unwrap();
    sorted_latencies.sort();
    Run { wall_time, sorted_latencies, outcome: outcome.into_inner().unwrap() }
}

fn run_dump(options: &Options) {
    let policy = load_policy(options);
    for (signal, body) in generate_requests(options, options.measured_requests(100)) {
        for text in texts_of(&policy, signal, &body) {
            let mut line = String::new();
            json::write_string(&mut line, &text);
            println!("{line}");
        }
    }
}

fn add_stats(total: &mut Stats, stats: &Stats) {
    total.cached += stats.cached;
    total.analyzed += stats.analyzed;
    total.elapsed += stats.elapsed;
    total.read_by_models += stats.read_by_models;
    total.reused_from_template += stats.reused_from_template;
    total.skipped_by_gate += stats.skipped_by_gate;
}

fn describe_stats(stats: &Stats) -> String {
    format!(
        "detector: {} cached, {} analyzed; of those, the models read {}, {} took a template's answer, {} passed the gate",
        stats.cached, stats.analyzed, stats.read_by_models, stats.reused_from_template, stats.skipped_by_gate
    )
}

fn run_engine(options: &Options) {
    let policy = load_policy(options);
    let loading = Instant::now();
    let detector = if options.patterns_only {
        Detector::patterns_only(options.cache)
    } else {
        Detector::new(&policy, &cli::workspace_path(&options.models), options.cache).unwrap_or_else(|error| fail(&error))
    };
    let load_time = loading.elapsed();
    let measured = options.measured_requests(300);
    let requests = generate_requests(options, options.warmup + measured);
    let collecting = Instant::now();
    let batches: Vec<Vec<String>> = requests.iter().map(|(signal, body)| texts_of(&policy, *signal, body)).collect();
    let collect_time = collecting.elapsed();
    let concurrency = options.concurrency.unwrap_or(1);
    println!(
        "engine: {} requests of {} items, warmup {}, concurrency {}, models {}, loaded in {:.1} s; load average {}",
        measured,
        options.items,
        options.warmup,
        concurrency,
        detector.model_names().join(","),
        load_time.as_secs_f64(),
        load_average()
    );
    let analyze = |_: &mut (), batch: &Vec<String>, total: &Mutex<Stats>| {
        let (_, stats) = detector.analyze(batch, &policy);
        add_stats(&mut total.lock().unwrap(), &stats);
    };
    let (warmup_batches, measured_batches) = batches.split_at(options.warmup.min(batches.len()));
    let warmup = run_concurrently(warmup_batches, concurrency, &|| (), &analyze);
    println!("warmup: {:.2} s, {} analyzed", warmup.wall_time.as_secs_f64(), warmup.outcome.analyzed);
    let run = run_concurrently(measured_batches, concurrency, &|| (), &analyze);
    let texts: usize = measured_batches.iter().map(|batch| batch.len()).sum();
    let seconds = run.wall_time.as_secs_f64();
    let collect_milliseconds_per_request = collect_time.as_secs_f64() * 1000.0 / batches.len().max(1) as f64;
    println!("requests: {measured} in {seconds:.2} s, {:.1} requests/s", measured as f64 / seconds);
    println!("texts: {texts}, {:.0} texts/s; {:.1} texts per request", texts as f64 / seconds, texts as f64 / measured.max(1) as f64);
    println!("{}", describe_stats(&run.outcome));
    println!(
        "latency per request: {}; collecting texts took {collect_milliseconds_per_request:.2} ms per request",
        latency_summary(&run.sorted_latencies)
    );
    println!("load average after: {}", load_average());
}

struct Poster {
    client: Client,
    headers: Headers,
}

fn run_http(options: &Options) {
    let url = Url::parse(&options.url).unwrap_or_else(|error| fail(&error));
    let measured = options.measured_requests(300);
    let requests = generate_requests(options, options.warmup + measured);
    let policy = load_policy(options);
    let (warmup_requests, measured_requests) = requests.split_at(options.warmup.min(requests.len()));
    let texts: usize = measured_requests.iter().map(|(signal, body)| otlp_redaction::collect_texts(&policy, *signal, body).map_or(0, |texts| texts.len())).sum();
    let concurrency = options.concurrency.unwrap_or(8);
    let base_path = url.path.trim_end_matches('/').to_string();
    println!(
        "http: {} requests of {} items to {}, warmup {}, concurrency {}; load average {}",
        measured,
        options.items,
        options.url,
        options.warmup,
        concurrency,
        load_average()
    );
    let new_poster = || {
        let mut headers = Headers::new();
        headers.add("Content-Type", "application/x-protobuf");
        Poster { client: Client::new(&url, Duration::from_secs(300)), headers }
    };
    let post = |poster: &mut Poster, (signal, body): &(Signal, Vec<u8>), failures: &Mutex<usize>| {
        let accepted = match poster.client.send("POST", &format!("{base_path}/v1/{}", signal.name()), &poster.headers, body) {
            Ok(response) => response.status / 100 == 2,
            Err(_) => false,
        };
        if !accepted {
            *failures.lock().unwrap() += 1;
        }
    };
    let warmup = run_concurrently(warmup_requests, concurrency, &new_poster, &post);
    println!("warmup: {:.2} s, {} failed", warmup.wall_time.as_secs_f64(), warmup.outcome);
    let run = run_concurrently(measured_requests, concurrency, &new_poster, &post);
    let seconds = run.wall_time.as_secs_f64();
    println!("requests: {measured} in {seconds:.2} s, {:.1} requests/s, {} failed", measured as f64 / seconds, run.outcome);
    println!("texts: {texts}, {:.0} texts/s", texts as f64 / seconds);
    println!("latency: {}", latency_summary(&run.sorted_latencies));
    println!("load average after: {}", load_average());
}

fn run_sink(options: &Options) {
    println!("sink: answering 200 on {}", options.listen);
    let served = http::serve(&options.listen, 16, Limits::default(), Duration::from_secs(120), |_| {
        Response::new(200, "application/x-protobuf", Vec::new())
    });
    if let Err(error) = served {
        fail(&format!("listen on {}: {error}", options.listen));
    }
}
