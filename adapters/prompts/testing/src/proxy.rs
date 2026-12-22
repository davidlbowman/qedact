use std::sync::{Arc, Mutex};

use findings::Mode;
use http::{Client, Limits, Request, Responder, Response, Url};
use prompt_adapter::{PromptAdapter, Settings};
use prompt_format::Format;
use service_testing::{serve, service, Serving, TIMEOUT};

use crate::stand_in_key;

pub const APP: &str = "clinic-chat";

pub struct Proxy {
    serving: Serving,
    received: Arc<Mutex<Vec<String>>>,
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
        let service = service(format.name, policy, Mode::Redact);
        let settings = Settings {
            format,
            listen: format!("127.0.0.1:{port}"),
            upstream: Client::new(&upstream, TIMEOUT),
            upstream_base_path: upstream.path.trim_end_matches('/').to_string(),
            threads: 4,
            max_body: 1 << 20,
            stand_in_key: stand_in_key(),
            key_is_generated: false,
        };
        Proxy { serving: serve(PromptAdapter::open(settings, None), service, port), received }
    }

    pub fn post(&self, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        let mut sent = headers.to_vec();
        sent.push(("Content-Type", "application/json"));
        self.serving.send("POST", path, &sent, body.as_bytes())
    }

    pub fn received(&self) -> Vec<String> {
        self.received.lock().unwrap().clone()
    }

    pub fn sent_only_findings(&self) -> bool {
        self.serving.telemetry.is_only_findings()
    }

    pub fn metrics(&self) -> String {
        self.serving.metrics()
    }
}
