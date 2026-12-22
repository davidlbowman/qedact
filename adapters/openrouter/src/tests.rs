use std::sync::{Arc, Mutex};
use std::time::Duration;

use detection::{Detection, Sources};
use findings::Mode;
use http::{Client, Headers, Request, Responder, Response, Url};
use json::Value;
use otlp::Signal;
use prompt_redaction::stand_ins::StandInKey;
use service::lifecycle::Lifecycle;
use service::{Service, TelemetrySink};
use telemetry::metrics::Metrics;

use crate::{OpenRouterAdapter, Settings};

const SSN: &str = "536-22-8814";
const EMAIL: &str = "ada.okafor@example.org";

struct Telemetry {
    sent: Mutex<Vec<Signal>>,
}

impl TelemetrySink for Telemetry {
    fn send(&self, signal: Signal, _: &[u8], _: &Metrics) {
        self.sent.lock().unwrap().push(signal);
    }
}

fn last_user_text(body: &[u8]) -> String {
    let request = json::parse(std::str::from_utf8(body).unwrap()).unwrap();
    let messages = request.get("messages").and_then(Value::as_array).unwrap();
    messages.iter().rev().find(|message| message.get("role").and_then(Value::as_str) == Some("user")).and_then(|message| message.get("content")).and_then(Value::as_str).unwrap().to_string()
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}

fn upstream_answer(received: &Mutex<Vec<String>>, request: &Request, responder: &mut Responder) -> Option<Response> {
    received.lock().unwrap().push(String::from_utf8(request.body.clone()).unwrap());
    if request.headers.get("Authorization") != Some("Bearer test-key") {
        return Some(Response::new(401, "application/json", b"{\"error\":{\"code\":401,\"message\":\"no key\"}}".to_vec()));
    }
    let reply = format!("You said: {}", last_user_text(&request.body));
    if !request.body.windows(13).any(|window| window == b"\"stream\":true") {
        let body = format!("{{\"id\":\"gen-1\",\"choices\":[{{\"index\":0,\"message\":{{\"role\":\"assistant\",\"content\":{}}},\"finish_reason\":\"stop\"}}]}}", quoted(&reply));
        return Some(Response::new(200, "application/json", body.into_bytes()));
    }
    let mut headers = Headers::new();
    headers.add("Content-Type", "text/event-stream");
    responder.start(200, &headers).ok()?;
    responder.send(b": OPENROUTER PROCESSING\n\n").ok()?;
    let characters: Vec<char> = reply.chars().collect();
    for piece in characters.chunks(4) {
        let event = format!("data: {{\"id\":\"gen-1\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{}}},\"finish_reason\":null}}]}}\n\n", quoted(&piece.iter().collect::<String>()));
        responder.send(event.as_bytes()).ok()?;
    }
    responder.send(b"data: {\"id\":\"gen-1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n").ok()?;
    None
}

fn service(policy: &str) -> Service {
    let path = format!("{}/prompt-policy-{}.toml", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()), policy.len());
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

fn chat_body(stream: bool) -> String {
    format!(r#"{{"model":"openai/gpt-4o","stream":{stream},"messages":[{{"role":"user","content":"SSN {SSN}, mail {EMAIL}"}}]}}"#)
}

fn send_chat(client: &Client, body: &str) -> (u16, String) {
    let mut headers = Headers::new();
    headers.add("Authorization", "Bearer test-key");
    headers.add("X-Title", "clinic-chat");
    headers.add("Content-Type", "application/json");
    let response = client.send("POST", "/api/v1/chat/completions", &headers, body.as_bytes()).unwrap();
    (response.status, String::from_utf8(response.body).unwrap())
}

fn streamed_content(events: &str) -> String {
    events
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|payload| json::parse(payload).ok())
        .flat_map(|chunk| chunk.get("choices").and_then(Value::as_array).cloned().unwrap_or_default())
        .filter_map(|choice| choice.get("delta").and_then(|delta| delta.get("content")).and_then(Value::as_str).map(str::to_string))
        .collect()
}

#[test]
fn proxies_chat_requests_with_stand_ins_and_restores_the_reply_whole_and_streamed() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let upstream_received = received.clone();
    std::thread::spawn(move || {
        http::serve_streaming("127.0.0.1:19392", 4, http::Limits::default(), Duration::from_secs(10), None, |request: &Request, responder: &mut Responder| {
            upstream_answer(&upstream_received, request, responder)
        })
    });
    let settings = Settings {
        listen: "127.0.0.1:19391".to_string(),
        upstream: Url::parse("http://127.0.0.1:19392/api/v1").unwrap(),
        client: Client::new(&Url::parse("http://127.0.0.1:19392").unwrap(), Duration::from_secs(10)),
        threads: 4,
        max_body: 1 << 20,
        stand_in_key: StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap(),
        key_is_generated: false,
    };
    let adapter = Arc::new(OpenRouterAdapter::open(settings, None));
    let service = Arc::new(service("[prompts]\nblock = ['CREDIT_CARD']\n"));
    let telemetry = Arc::new(Telemetry { sent: Mutex::new(Vec::new()) });
    {
        let (adapter, service, telemetry) = (adapter.clone(), service.clone(), telemetry.clone());
        std::thread::spawn(move || adapter.serve(&service, telemetry.as_ref()));
    }
    let client = Client::new(&Url::parse("http://127.0.0.1:19391").unwrap(), Duration::from_secs(10));
    wait_for(&client);

    let (status, whole) = send_chat(&client, &chat_body(false));
    assert_eq!(status, 200, "{whole}");
    let content = json::parse(&whole).unwrap().get("choices").and_then(Value::as_array).unwrap()[0].get("message").unwrap().get("content").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(content, format!("You said: SSN {SSN}, mail {EMAIL}"));

    let (status, events) = send_chat(&client, &chat_body(true));
    assert_eq!(status, 200, "{events}");
    assert!(events.contains(": OPENROUTER PROCESSING") && events.contains("data: [DONE]"));
    assert_eq!(streamed_content(&events), format!("You said: SSN {SSN}, mail {EMAIL}"));

    let upstream_saw = received.lock().unwrap().clone();
    assert_eq!(upstream_saw.len(), 2);
    assert!(upstream_saw.iter().all(|body| !body.contains(SSN) && !body.contains(EMAIL) && body.contains("[US_SSN_")), "{upstream_saw:?}");
    assert_eq!(last_user_text(upstream_saw[0].as_bytes()), last_user_text(upstream_saw[1].as_bytes()));

    let (status, blocked) = send_chat(&client, r#"{"messages":[{"role":"user","content":"card 4111 1111 1111 1111"}]}"#);
    assert_eq!(status, 403);
    assert!(blocked.contains("CREDIT_CARD") && !blocked.contains("4111"));
    assert_eq!(received.lock().unwrap().len(), 2);

    let (status, invalid) = send_chat(&client, "{\"messages\": 3}");
    assert_eq!((status, invalid.contains("messages must be an array")), (400, true));

    let mut no_key = Headers::new();
    no_key.add("Content-Type", "application/json");
    let rejected = client.send("POST", "/v1/chat/completions", &no_key, chat_body(false).as_bytes()).unwrap();
    assert_eq!(rejected.status, 401);

    assert!(telemetry.sent.lock().unwrap().iter().all(|signal| *signal == Signal::Logs) && !telemetry.sent.lock().unwrap().is_empty());
    let metrics = service.metrics.prometheus_text();
    assert!(metrics.contains("qedact_prompt_requests_total{outcome=\"forwarded\",app=\"clinic-chat\"} 2"), "{metrics}");
    assert!(metrics.contains("outcome=\"blocked\"") && metrics.contains("signal=\"prompts\""));
}

#[test]
fn names_the_calling_app_from_its_title_or_referer() {
    let mut headers = Headers::new();
    assert_eq!(crate::proxy::calling_app(&headers), "unnamed-app");
    headers.add("HTTP-Referer", "https://intake.example.org/chat?x=1");
    assert_eq!(crate::proxy::calling_app(&headers), "intake.example.org");
    headers.add("X-Title", "Intake Assistant");
    assert_eq!(crate::proxy::calling_app(&headers), "Intake Assistant");
}

#[test]
fn forwards_only_the_origin_of_a_referer() {
    let origin = |referer: &str| crate::proxy::origin_of(referer);
    assert_eq!(origin("https://intake.example.org/patients/Ada-Okafor?ssn=1").as_deref(), Some("https://intake.example.org"));
    assert_eq!(origin("http://ada:secret@localhost:3000#x").as_deref(), Some("http://localhost:3000"));
    assert_eq!(origin("Ada Okafor"), None);
    assert_eq!(origin("https:///patients"), None);
}
