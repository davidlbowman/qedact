use std::sync::{Arc, Mutex};
use std::time::Duration;

use detection::{Detection, Sources};
use findings::Mode;
use http::{Client, Headers, Url};
use otlp::Signal;
use service::lifecycle::Lifecycle;
use service::{Adapter, Service, TelemetrySink};
use telemetry::metrics::Metrics;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const STAND_IN_KEY_HEX: &str = "000102030405060708090a0b0c0d0e0f";
pub const SSN: &str = "536-22-8814";
pub const EMAIL: &str = "ada.okafor@example.org";

#[derive(Default)]
pub struct SentTelemetry {
    sent: Mutex<Vec<(Signal, Vec<u8>)>>,
}

impl TelemetrySink for SentTelemetry {
    fn send(&self, signal: Signal, request: &[u8], _: &Metrics) {
        self.sent.lock().unwrap().push((signal, request.to_vec()));
    }
}

impl SentTelemetry {
    pub fn is_only_findings(&self) -> bool {
        let sent = self.sent.lock().unwrap();
        !sent.is_empty() && sent.iter().all(|(signal, _)| *signal == Signal::Logs)
    }

    pub fn holds(&self, text: &str) -> bool {
        let sent = self.sent.lock().unwrap();
        sent.iter().any(|(_, request)| request.windows(text.len()).any(|window| window == text.as_bytes()))
    }
}

pub fn service(name: &str, policy: &str, mode: Mode) -> Service {
    let path = scratch::path(&format!("policy-{name}.toml"));
    std::fs::write(&path, policy).unwrap();
    let detection = Detection::load(Sources { policy_path: &path, codeowners_path: None, models_folder: "/nowhere", cache_size: 100 }).unwrap();
    Service { mode, detection, metrics: Metrics::new(0), lifecycle: Lifecycle::new(), instance: "qedact-test".to_string(), sends_finding_logs: true }
}

pub struct Serving {
    pub client: Client,
    pub service: Arc<Service>,
    pub telemetry: Arc<SentTelemetry>,
}

pub fn serve<Served: Adapter + Send + 'static>(adapter: Served, service: Service, port: u16) -> Serving {
    let service = Arc::new(service);
    let telemetry = Arc::new(SentTelemetry::default());
    {
        let (service, telemetry) = (service.clone(), telemetry.clone());
        std::thread::spawn(move || adapter.serve(&service, telemetry.as_ref()));
    }
    let client = Client::new(&Url::parse(&format!("http://127.0.0.1:{port}")).unwrap(), TIMEOUT);
    for _ in 0..200 {
        if client.send("GET", "/healthz", &Headers::new(), b"").is_ok() {
            return Serving { client, service, telemetry };
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the adapter never listened");
}

impl Serving {
    pub fn send(&self, method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String) {
        let mut sent = Headers::new();
        headers.iter().for_each(|(name, value)| sent.add(name, value));
        let response = self.client.send(method, target, &sent, body).unwrap();
        (response.status, String::from_utf8(response.body).unwrap())
    }

    pub fn metrics(&self) -> String {
        self.service.metrics.prometheus_text()
    }
}
