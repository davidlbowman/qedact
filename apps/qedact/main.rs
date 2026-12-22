mod check;
mod configuration;
#[cfg(test)]
mod shipped_policy_tests;

use std::signal::{Signal, Signals};
use std::time::{Duration, Instant};

use detection::{Detection, Sources};
use findings::Mode;
use http::{Client, Headers, Limits, Url};
use openrouter_adapter::OpenRouterAdapter;
use otlp_adapter::OtlpAdapter;
use service::lifecycle::Lifecycle;
use service::Service;
use telemetry::log::{self, fail, Field};
use telemetry::metrics::Metrics;

use configuration::{policy_path, Configuration, DEFAULT_HEALTH_LISTEN};

const USAGE: &str = "qedact: finds, redacts and reports PHI and PII in OTLP telemetry and in AI chat requests.

Settings, from the environment:
  QEDACT_UPSTREAM            where redacted telemetry goes, as http(s)://host:4318 (required)
  QEDACT_CA_FILE             PEM roots trusted for an https upstream (/etc/ssl/certs/ca-certificates.crt)
  QEDACT_UPSTREAM_CERT       a PEM chain to show an https upstream that asks (mTLS), with
  QEDACT_UPSTREAM_KEY          its PEM key, EC P-256 or Ed25519
  QEDACT_TLS_CERT            a PEM chain, leaf first, to serve OTLP over TLS, with
  QEDACT_TLS_KEY               its PEM key, EC P-256 or Ed25519 (both listeners; plain if unset)
  QEDACT_HEALTH_LISTEN       a plain-HTTP address for health checks and /metrics (127.0.0.1:13133)
  QEDACT_LISTEN              the address for OTLP/HTTP (0.0.0.0:4318)
  QEDACT_GRPC_LISTEN         the address for OTLP/gRPC, or off (0.0.0.0:4317)
  QEDACT_POLICY              the policy file (/etc/qedact/qedact.toml)
  QEDACT_POLICY_RELOAD       seconds between checks of the policy file for changes, or off (10)
  QEDACT_CODEOWNERS          a CODEOWNERS file whose owners findings are routed to, before the
                               policy's [[owners.rules]] (none)
  QEDACT_MODELS              the folder the policy's model paths are in (/models)
  QEDACT_MODE                redact, or flag to report and forward unchanged (redact)
  QEDACT_UPSTREAM_HEADERS    headers for upstream, as k=v,k=v
  QEDACT_THREADS             HTTP connections served at once (16)
  QEDACT_GRPC_CONNECTIONS    gRPC connections served at once (64)
  QEDACT_CACHE               texts whose detections are kept (100000)
  QEDACT_TIMEOUT             seconds to wait for upstream (30)
  QEDACT_MAX_BODY_MIB        the largest request, after decompression (64)
  QEDACT_QUEUE               memory or disk to answer once a request is queued for upstream,
                               or off to wait for upstream and answer with its answer (memory)
  QEDACT_QUEUE_DIR           the folder a disk queue keeps requests in (/var/lib/qedact/queue)
  QEDACT_QUEUE_SIZE          requests the sending queue holds (1000)
  QEDACT_QUEUE_MAX_MIB       gzipped MiB the sending queue holds (1024)
  QEDACT_QUEUE_CONSUMERS     requests sent upstream at once from the queue (10)
  QEDACT_RETRY_INITIAL       seconds before the first retry (5)
  QEDACT_RETRY_MAX_INTERVAL  the longest wait between retries, in seconds (30)
  QEDACT_RETRY_MAX_ELAPSED   seconds after which a request is dropped, or off (300)
  QEDACT_METRICS_INTERVAL    seconds between pushes of qedact's metrics upstream, or off (15)
  QEDACT_SHUTDOWN_TIMEOUT    seconds to drain on SIGTERM before exiting (10)
  QEDACT_NO_FINDING_LOGS     set to send no findings upstream

The prompt adapter, a proxy for OpenRouter-style chat completions (off unless listening):
  QEDACT_PROMPT_LISTEN       the address for POST /api/v1/chat/completions, or off (off); TLS as
                               for OTLP/HTTP when QEDACT_TLS_CERT and QEDACT_TLS_KEY are set
  QEDACT_PROMPT_UPSTREAM     the provider's API base (https://openrouter.ai/api/v1)
  QEDACT_PROMPT_KEY          hex, 16 bytes or more: the key stand-ins are derived from, so the same
                               value gets the same stand-in on every turn (a new key each start)
  QEDACT_PROMPT_THREADS      chat connections served at once (32)
  QEDACT_PROMPT_TIMEOUT      seconds to wait on each read from the provider (300)
  QEDACT_PROMPT_MAX_BODY_MIB the largest chat request (32)

SIGHUP reloads the policy. SIGTERM and SIGINT stop taking requests, drain, and exit.
qedact healthcheck exits 0 if the qedact on this host is ready.
qedact check validates a policy and shows what it finds in text on standard input; see
qedact check --help.";

const HEALTH_LISTENER_THREADS: usize = 2;
const SUBSCRIBED_SIGNALS: [Signal; 3] = [Signal::Terminate, Signal::Interrupt, Signal::Hangup];

struct App {
    service: Service,
    otlp: OtlpAdapter,
    prompts: Option<OpenRouterAdapter>,
    metrics_interval: Option<Duration>,
}

struct Timings {
    health_listen: String,
    policy_reload_interval: Option<Duration>,
    shutdown_timeout: Duration,
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("check") {
        return check::check(std::env::args().skip(2), policy_path());
    }
    if std::env::args().skip(1).any(|argument| argument == "-h" || argument == "--help") {
        println!("{USAGE}");
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let health_listen = settings::text_or("QEDACT_HEALTH_LISTEN", DEFAULT_HEALTH_LISTEN);
        std::process::exit(if health_listener_is_ready(&health_listen) { 0 } else { 1 });
    }
    let signals = Signals::new(&SUBSCRIBED_SIGNALS)
        .map_err(|error| log::warn("signals keep their usual effect; qedact can't drain or reload on them", &[("error", Field::Text(&error.to_string()))]))
        .ok();
    let configuration = Configuration::from_environment().unwrap_or_else(|error| fail(&error));
    let (app, timings) = start(configuration);
    let listening = &app.otlp.listening;
    log::info(
        "qedact is up",
        &[
            ("listen", Field::Text(&listening.http_listen)),
            ("grpc", Field::Text(listening.grpc_listen.as_deref().unwrap_or("off"))),
            ("tls", Field::Flag(listening.http_tls.is_some())),
            ("health", Field::Text(&timings.health_listen)),
            ("queue", Field::Text(app.otlp.queue_name())),
            ("prompts", Field::Text(app.prompts.as_ref().map_or("off", |prompts| prompts.listen_address()))),
        ],
    );
    if app.prompts.as_ref().is_some_and(|prompts| prompts.key_is_generated()) {
        log::warn("QEDACT_PROMPT_KEY is unset: stand-ins come from a key made at this start, so they change when qedact restarts", &[]);
    }
    let app = &app;
    let timings = &timings;
    std::thread::scope(|scope| {
        scope.spawn(|| serve_health(&app.service, &timings.health_listen));
        if let Some(interval) = app.metrics_interval {
            scope.spawn(move || push_metrics_every(app, interval));
        }
        if let Some(interval) = timings.policy_reload_interval {
            scope.spawn(move || watch_policy(&app.service, interval));
        }
        if let Some(signals) = &signals {
            scope.spawn(move || watch_signals(app, signals, timings.shutdown_timeout));
        }
        if let Some(prompts) = &app.prompts {
            scope.spawn(move || prompts.serve(&app.service, &app.otlp));
        }
        app.otlp.serve(&app.service);
    });
}

fn start(configuration: Configuration) -> (App, Timings) {
    let metrics = Metrics::new(log::now_nanos());
    let started = Instant::now();
    let sources = Sources {
        policy_path: &configuration.policy_path,
        codeowners_path: configuration.codeowners_path.as_deref(),
        models_folder: &configuration.models_folder,
        cache_size: configuration.cache_size,
    };
    let detection = Detection::load(sources).unwrap_or_else(|error| fail(&error));
    log::info(
        "models loaded",
        &[("models", Field::Text(&detection.model_names().join(","))), ("ms", Field::Number(started.elapsed().as_millis() as u64))],
    );
    let prompt_tls = configuration.otlp.listening.http_tls.clone();
    let prompts = configuration.prompts.map(|settings| OpenRouterAdapter::open(settings, prompt_tls));
    let otlp = OtlpAdapter::open(configuration.otlp, &metrics);
    if configuration.mode == Mode::Flag {
        log::warn("flag mode: findings are reported, and the data is forwarded UNREDACTED", &[]);
    }
    let service = Service {
        mode: configuration.mode,
        detection,
        metrics,
        lifecycle: Lifecycle::new(),
        instance: configuration.instance,
        sends_finding_logs: configuration.sends_finding_logs,
    };
    let timings = Timings {
        health_listen: configuration.health_listen,
        policy_reload_interval: configuration.policy_reload_interval,
        shutdown_timeout: configuration.shutdown_timeout,
    };
    (App { service, otlp, prompts, metrics_interval: configuration.metrics_interval }, timings)
}

fn health_listener_is_ready(health_listen: &str) -> bool {
    let port = health_listen.rsplit(':').next().unwrap_or("13133");
    let url = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap_or_else(|error| fail(&error));
    Client::new(&url, Duration::from_secs(5)).send("GET", "/readyz", &Headers::new(), b"").map_or(false, |response| response.status == 200)
}

fn push_metrics_every(app: &App, interval: Duration) {
    loop {
        std::thread::sleep(interval);
        if !app.service.lifecycle.is_draining() {
            app.service.push_metrics(&app.otlp);
        }
    }
}

fn watch_policy(service: &Service, interval: Duration) {
    loop {
        std::thread::sleep(interval);
        service.reload_policy("file change");
    }
}

fn watch_signals(app: &App, signals: &Signals, shutdown_timeout: Duration) {
    std::thread::scope(|scope| loop {
        match signals.wait() {
            Ok(Signal::Hangup) => app.service.reload_policy("SIGHUP"),
            Ok(Signal::Terminate | Signal::Interrupt) if app.service.lifecycle.start_draining() => {
                scope.spawn(move || shut_down(app, shutdown_timeout));
            }
            Ok(Signal::Terminate | Signal::Interrupt) => {
                log::warn("stopping at a second signal, without waiting for the drain", &[]);
                std::process::exit(1);
            }
            Ok(_) => {}
            Err(error) => {
                log::error("reading signals failed; they are no longer handled", &[("error", Field::Text(&error.to_string()))]);
                return;
            }
        }
    });
}

fn shut_down(app: &App, timeout: Duration) -> ! {
    let deadline = Instant::now() + timeout;
    log::info("draining: no new requests; finishing those in flight and the queue", &[("timeout_ms", Field::Number(timeout.as_millis() as u64))]);
    let unfinished_requests = app.service.lifecycle.wait_for_requests(deadline);
    if app.metrics_interval.is_some() {
        app.service.push_metrics(&app.otlp);
    }
    let unsent_exports = app.otlp.wait_until_sent(deadline);
    let fields = [("unfinished_requests", Field::Number(unfinished_requests as u64)), ("unsent_exports", Field::Number(unsent_exports as u64))];
    if unfinished_requests + unsent_exports == 0 {
        log::info("stopped after draining", &fields);
    } else if app.otlp.keeps_unsent_on_disk() {
        log::warn("stopped at the shutdown timeout; unsent requests stay in the queue folder for the next start", &fields);
    } else {
        log::warn("stopped at the shutdown timeout, with work left", &fields);
    }
    std::process::exit(0)
}

fn serve_health(service: &Service, listen: &str) {
    let limits = Limits { max_head: 8 * 1024, max_body: 0 };
    let answer = |request: &http::Request| service.answer_health_listener(request);
    if let Err(error) = http::serve(listen, HEALTH_LISTENER_THREADS, limits, Duration::from_secs(10), answer) {
        fail(&format!("listen on {listen}: {error}"));
    }
}
