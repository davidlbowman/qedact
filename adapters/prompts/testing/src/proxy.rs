use std::sync::{Arc, Mutex};
use std::time::Duration;

use detection::{Detection, Sources};
use findings::Mode;
use http::{Client, Headers, Limits, Request, Responder, Response, Url};
use otlp::Signal;
use prompt_adapter::{PromptAdapter, Settings};
use prompt_format::Format;
use service::lifecycle::Lifecycle;
use service::{Adapter, Service, TelemetrySink};
use telemetry::metrics::Metrics;

use crate::stand_in_key;

pub const APP: &str = "clinic-chat";
const TIMEOUT: Duration = Duration::from_secs(10);

struct Telemetry {
    sent: Mutex<Vec<Signal>>,
}

impl TelemetrySink for Telemetry {
    fn send(&self, signal: Signal, _: &[u8], _: &Metrics) {
        self.sent.lock().unwrap().push(signal);
    }
}

pub struct Proxy {
    client: Client,
    service: Arc<Service>,
    telemetry: Arc<Telemetry>,
    received: Arc<Mutex<Vec<String>>>,
}

fn service(name: &str, policy: &str) -> Service {
    let path = format!("{}/prompt-policy-{name}.toml", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()));
    std::fs::write(&path, policy).unwrap();
    let detection = Detection::load(Sources { policy_path: &path, codeowners_path: None, models_folder: "/nowhere", cache_size: 100 }).unwrap();
    Service { mode: Mode::Redact, detection, metrics: Metrics::new(0), lifecycle: Lifecycle::new(), instance: "qedact-test".to_string(), sends_finding_logs: true }
}

fn wait_for(client: &Client) {
    for _ in 0..100 {
        if client.send("GET", "/healthz", &Headers::new(), b"").is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the adapter never listened");
}

impl Proxy {
    pub fn start(format: Format, port: u16, upstream_path: &str, policy: &str, answer: fn(&Request, &mut Responder) -> Option<Response>) -> Proxy {
        let received = Arc::new(Mutex::new(Vec::new()));
        let upstream_received = received.clone();
        let upstream_address = format!("127.0.0.1:{}", port + 1);
        let upstream_url = format!("http://{upstream_address}{upstream_path}");
        std::thread::spawn(move || {
            http::serve_streaming(&upstream_address, 4, Limits::default(), TIMEOUT, None, |request: &Request, responder: &mut Responder| {
                upstream_received.lock().unwrap().push(String::from_utf8(request.body.clone()).unwrap());
                answer(request, responder)
            })
        });
        let upstream = Url::parse(&upstream_url).unwrap();
        let service = Arc::new(service(format.name, policy));
        let settings = Settings {
            format,
            listen: format!("127.0.0.1:{port}"),
            client: Client::new(&upstream, TIMEOUT),
            upstream,
            threads: 4,
            max_body: 1 << 20,
            stand_in_key: stand_in_key(),
            key_is_generated: false,
        };
        let adapter = PromptAdapter::open(settings, None);
        let telemetry = Arc::new(Telemetry { sent: Mutex::new(Vec::new()) });
        {
            let (service, telemetry) = (service.clone(), telemetry.clone());
            std::thread::spawn(move || adapter.serve(&service, telemetry.as_ref()));
        }
        let client = Client::new(&Url::parse(&format!("http://127.0.0.1:{port}")).unwrap(), TIMEOUT);
        wait_for(&client);
        Proxy { client, service, telemetry, received }
    }

    pub fn post(&self, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        let mut sent = Headers::new();
        for (name, value) in headers {
            sent.add(name, value);
        }
        sent.add("Content-Type", "application/json");
        let response = self.client.send("POST", path, &sent, body.as_bytes()).unwrap();
        (response.status, String::from_utf8(response.body).unwrap())
    }

    pub fn received(&self) -> Vec<String> {
        self.received.lock().unwrap().clone()
    }

    pub fn sent_only_findings(&self) -> bool {
        let sent = self.telemetry.sent.lock().unwrap();
        !sent.is_empty() && sent.iter().all(|signal| *signal == Signal::Logs)
    }

    pub fn metrics(&self) -> String {
        self.service.metrics.prometheus_text()
    }
}
