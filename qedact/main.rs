mod configuration;
mod delivery;
mod detection;
mod export;
mod findings;
mod identity;
mod journal;
mod lifecycle;
mod log;
mod metrics;
mod owners;
#[cfg(test)]
mod shipped_policy_tests;
mod upstream;

use std::io;
use std::net::{TcpListener, TcpStream};
use std::signal::{Signal, Signals};
use std::time::{Duration, Instant};

use http::{Client, Headers, Limits, ServerConfig, Url};
use otlp::Signal as TelemetrySignal;
use redaction::Mode;

use configuration::{Configuration, QueueSettings, QueueStorage, Serving, DEFAULT_HEALTH_LISTEN};
use delivery::{Delivery, SendingQueue};
use detection::{Detection, Reload, Sources};
use lifecycle::Lifecycle;
use log::Field;
use metrics::{Metrics, POLICY_RELOADS};

const USAGE: &str = "qedact: finds, redacts and reports PHI and PII in OTLP telemetry.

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

SIGHUP reloads the policy. SIGTERM and SIGINT stop taking requests, drain, and exit.
qedact healthcheck exits 0 if the qedact on this host is ready.";

const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const HEALTH_LISTENER_THREADS: usize = 2;
const SUBSCRIBED_SIGNALS: [Signal; 3] = [Signal::Terminate, Signal::Interrupt, Signal::Hangup];

pub struct App {
    mode: Mode,
    detection: Detection,
    delivery: Delivery,
    metrics: Metrics,
    lifecycle: Lifecycle,
    max_body: usize,
    sends_finding_logs: bool,
    instance: String,
    metrics_interval: Option<Duration>,
}

fn fail(message: &str) -> ! {
    log::error(message, &[]);
    std::process::exit(2)
}

fn main() {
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
    let (app, serving) = start(configuration);
    log::info(
        "qedact is up",
        &[
            ("listen", Field::Text(&serving.http_listen)),
            ("grpc", Field::Text(serving.grpc_listen.as_deref().unwrap_or("off"))),
            ("tls", Field::Flag(serving.http_tls.is_some())),
            ("health", Field::Text(&serving.health_listen)),
            ("queue", Field::Text(app.delivery.queue.as_ref().map_or("off", |queue| queue.storage_name()))),
        ],
    );
    let app = &app;
    let serving = &serving;
    std::thread::scope(|scope| {
        scope.spawn(|| serve_health(app, &serving.health_listen));
        if let Some(queue) = &app.delivery.queue {
            for _ in 0..queue.consumers {
                scope.spawn(|| app.delivery.consume(&app.metrics));
            }
        }
        if let Some(interval) = app.metrics_interval {
            scope.spawn(move || push_metrics_every(app, interval));
        }
        if let Some(interval) = serving.policy_reload_interval {
            scope.spawn(move || watch_policy(app, interval));
        }
        if let Some(signals) = &signals {
            scope.spawn(move || watch_signals(app, signals, serving.shutdown_timeout));
        }
        if let Some(grpc_listen) = &serving.grpc_listen {
            scope.spawn(|| serve_grpc(app, grpc_listen, serving.grpc_tls.as_ref(), serving.grpc_connections));
        }
        serve_http(app, &serving.http_listen, serving.http_tls.as_ref(), serving.http_threads);
    });
}

fn start(configuration: Configuration) -> (App, Serving) {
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
    let queue = configuration.queue.map(|settings| open_queue(settings, &metrics));
    if configuration.mode == Mode::Flag {
        log::warn("flag mode: findings are reported, and the data is forwarded UNREDACTED", &[]);
    }
    let app = App {
        mode: configuration.mode,
        detection,
        delivery: Delivery { upstream: configuration.upstream, queue },
        metrics,
        lifecycle: Lifecycle::new(),
        max_body: configuration.max_body,
        sends_finding_logs: configuration.sends_finding_logs,
        instance: configuration.instance,
        metrics_interval: configuration.metrics_interval,
    };
    (app, configuration.serving)
}

fn open_queue(settings: QueueSettings, metrics: &Metrics) -> SendingQueue {
    match settings.storage {
        QueueStorage::Memory => SendingQueue::new(settings.limits, settings.consumers, settings.backoff, metrics),
        QueueStorage::Disk { folder } => SendingQueue::on_disk(settings.limits, settings.consumers, settings.backoff, &folder, metrics)
            .unwrap_or_else(|error| fail(&format!("the queue folder: {error}"))),
    }
}

fn health_listener_is_ready(health_listen: &str) -> bool {
    let port = health_listen.rsplit(':').next().unwrap_or("13133");
    let url = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap_or_else(|error| fail(&error));
    Client::new(&url, Duration::from_secs(5)).send("GET", "/readyz", &Headers::new(), b"").map_or(false, |response| response.status == 200)
}

fn push_metrics(app: &App) {
    let request = app.metrics.otlp_request(&identity::resource(&app.instance), &identity::scope(), log::now_nanos());
    app.delivery.hand_off_own(TelemetrySignal::Metrics, &request, &app.metrics);
}

fn push_metrics_every(app: &App, interval: Duration) {
    loop {
        std::thread::sleep(interval);
        if !app.lifecycle.is_draining() {
            push_metrics(app);
        }
    }
}

fn reload_policy(app: &App, trigger: &str) {
    match app.detection.reload_if_changed() {
        Reload::Unchanged | Reload::StillRefused => {
            if trigger == "SIGHUP" {
                log::info("the policy is unchanged", &[("trigger", Field::Text(trigger))]);
            }
        }
        Reload::Applied { models_reloaded } => {
            log::info("policy reloaded", &[("trigger", Field::Text(trigger)), ("models_reloaded", Field::Flag(models_reloaded))]);
            app.metrics.add(&POLICY_RELOADS, &[("outcome", "applied")], 1.0);
        }
        Reload::Refused(error) => {
            log::error("kept the running policy; the changed one is refused", &[("trigger", Field::Text(trigger)), ("error", Field::Text(&error))]);
            app.metrics.add(&POLICY_RELOADS, &[("outcome", "refused")], 1.0);
        }
    }
}

fn watch_policy(app: &App, interval: Duration) {
    loop {
        std::thread::sleep(interval);
        reload_policy(app, "file change");
    }
}

fn watch_signals(app: &App, signals: &Signals, shutdown_timeout: Duration) {
    std::thread::scope(|scope| loop {
        match signals.wait() {
            Ok(Signal::Hangup) => reload_policy(app, "SIGHUP"),
            Ok(Signal::Terminate | Signal::Interrupt) if app.lifecycle.start_draining() => {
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
    let unfinished_requests = app.lifecycle.wait_for_requests(deadline);
    if app.metrics_interval.is_some() {
        push_metrics(app);
    }
    let unsent_exports = app.delivery.wait_until_sent(deadline);
    let fields = [("unfinished_requests", Field::Number(unfinished_requests as u64)), ("unsent_exports", Field::Number(unsent_exports as u64))];
    let kept_on_disk = app.delivery.queue.as_ref().is_some_and(|queue| queue.is_on_disk());
    if unfinished_requests + unsent_exports == 0 {
        log::info("stopped after draining", &fields);
    } else if kept_on_disk {
        log::warn("stopped at the shutdown timeout; unsent requests stay in the queue folder for the next start", &fields);
    } else {
        log::warn("stopped at the shutdown timeout, with work left", &fields);
    }
    std::process::exit(0)
}

fn serve_health(app: &App, listen: &str) {
    let limits = Limits { max_head: 8 * 1024, max_body: 0 };
    let answer = |request: &http::Request| export::answer_health_listener(app, request);
    if let Err(error) = http::serve(listen, HEALTH_LISTENER_THREADS, limits, Duration::from_secs(10), answer) {
        fail(&format!("listen on {listen}: {error}"));
    }
}

fn serve_grpc(app: &App, listen: &str, tls: Option<&ServerConfig>, connections: usize) {
    let limits = grpc::Limits::new(app.max_body);
    let handler = |call: &grpc::Call| export::export_grpc(app, call);
    let listener = TcpListener::bind(listen).unwrap_or_else(|error| fail(&format!("listen on {listen}: {error}")));
    match tls {
        None => grpc::serve_on(&listener, connections, limits, IDLE_CONNECTION_TIMEOUT, &|tcp: TcpStream| Ok(tcp), &grpc::OTLP_METHODS, handler),
        Some(config) => grpc::serve_on(
            &listener,
            connections,
            limits,
            IDLE_CONNECTION_TIMEOUT,
            &|tcp: TcpStream| accept_tls(tcp, config),
            &grpc::OTLP_METHODS,
            handler,
        ),
    }
}

fn serve_http(app: &App, listen: &str, tls: Option<&ServerConfig>, threads: usize) {
    let limits = Limits { max_head: 64 * 1024, max_body: app.max_body };
    let served = http::serve_with(listen, threads, limits, IDLE_CONNECTION_TIMEOUT, tls, |request| export::handle_http(app, request));
    if let Err(error) = served {
        fail(&format!("listen on {listen}: {error}"));
    }
}

struct TlsTransport(tls::TlsStream<TcpStream>);

impl http2::Transport for TlsTransport {
    type Reader = tls::TlsReader;
    type Writer = tls::TlsWriter;

    fn split(self) -> io::Result<(tls::TlsReader, tls::TlsWriter)> {
        self.0.split()
    }

    fn close(writer: &mut tls::TlsWriter) {
        writer.close()
    }
}

fn accept_tls(tcp: TcpStream, config: &ServerConfig) -> io::Result<TlsTransport> {
    let socket = tcp.try_clone()?;
    socket.set_read_timeout(Some(TLS_HANDSHAKE_TIMEOUT))?;
    let stream = tls::TlsStream::accept(tcp, config).map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))?;
    socket.set_read_timeout(Some(IDLE_CONNECTION_TIMEOUT))?;
    Ok(TlsTransport(stream))
}
