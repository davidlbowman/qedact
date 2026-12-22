use std::sync::{Arc, Mutex};
use std::time::Duration;

use detection::{Detection, Sources};
use findings::Mode;
use http::{Client, Headers, Url};
use otlp::Signal;
use service::lifecycle::Lifecycle;
use service::{Adapter, Service, TelemetrySink};
use telemetry::metrics::Metrics;

use crate::NotesAdapter;

const LISTEN: &str = "127.0.0.1:19395";
const SSN: &str = "536-22-8814";

struct Telemetry {
    sent: Mutex<Vec<Signal>>,
}

impl TelemetrySink for Telemetry {
    fn send(&self, signal: Signal, _: &[u8], _: &Metrics) {
        self.sent.lock().unwrap().push(signal);
    }
}

fn service() -> Service {
    let path = format!("{}/notes-policy.toml", std::env::var("TEST_TMPDIR").unwrap());
    std::fs::write(&path, "").unwrap();
    let detection = Detection::load(Sources { policy_path: &path, codeowners_path: None, models_folder: "/nowhere", cache_size: 100 }).unwrap();
    Service { mode: Mode::Redact, detection, metrics: Metrics::new(0), lifecycle: Lifecycle::new(), instance: "qedact-test".to_string(), sends_finding_logs: true }
}

fn post(client: &Client, note: &[u8]) -> (u16, String) {
    for _ in 0..100 {
        if let Ok(response) = client.send("POST", "/notes", &Headers::new(), note) {
            return (response.status, String::from_utf8(response.body).unwrap());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the adapter never listened");
}

#[test]
fn redacts_reports_refuses_and_drains() {
    let service = Arc::new(service());
    let telemetry = Arc::new(Telemetry { sent: Mutex::new(Vec::new()) });
    {
        let (service, telemetry) = (service.clone(), telemetry.clone());
        std::thread::spawn(move || NotesAdapter { listen: LISTEN.to_string() }.serve(&service, telemetry.as_ref()));
    }
    let client = Client::new(&Url::parse(&format!("http://{LISTEN}")).unwrap(), Duration::from_secs(10));
    let (status, redacted) = post(&client, format!("SSN {SSN} on file").as_bytes());
    assert!(status == 200 && redacted.contains("on file") && !redacted.contains(SSN), "{redacted}");
    assert!(*telemetry.sent.lock().unwrap() == [Signal::Logs]);
    assert!(service.metrics.prometheus_text().contains("signal=\"notes\""));
    assert_eq!(post(&client, b"\xff\xfe").0, 400);
    service.lifecycle.start_draining();
    assert_eq!(post(&client, b"hello").0, 503);
}
