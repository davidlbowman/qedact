use http::{Headers, Request, Responder, Response};
use json::{quoted, Value};
use prompt_testing::{Proxy, EMAIL, SSN};

use crate::format;

fn last_user_text(body: &[u8]) -> String {
    let request = json::parse(std::str::from_utf8(body).unwrap()).unwrap();
    let messages = request.get("messages").and_then(Value::as_array).unwrap();
    messages.iter().rev().find(|message| message.get("role").and_then(Value::as_str) == Some("user")).and_then(|message| message.get("content")).and_then(Value::as_str).unwrap().to_string()
}

fn upstream_answer(request: &Request, responder: &mut Responder) -> Option<Response> {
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

fn chat_body(stream: bool) -> String {
    format!(r#"{{"model":"openai/gpt-4o","stream":{stream},"messages":[{{"role":"user","content":"SSN {SSN}, mail {EMAIL}"}}]}}"#)
}

fn send_chat(proxy: &Proxy, body: &str) -> (u16, String) {
    proxy.post("/api/v1/chat/completions", &[("Authorization", "Bearer test-key"), ("X-Title", "clinic-chat")], body)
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
    let proxy = Proxy::start(format(), 19391, "/api/v1", "[prompts]\nblock = ['CREDIT_CARD']\n", upstream_answer);

    let (status, whole) = send_chat(&proxy, &chat_body(false));
    assert_eq!(status, 200, "{whole}");
    let content = json::parse(&whole).unwrap().get("choices").and_then(Value::as_array).unwrap()[0].get("message").unwrap().get("content").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(content, format!("You said: SSN {SSN}, mail {EMAIL}"));

    let (status, events) = send_chat(&proxy, &chat_body(true));
    assert_eq!(status, 200, "{events}");
    assert!(events.contains(": OPENROUTER PROCESSING") && events.contains("data: [DONE]"));
    assert_eq!(streamed_content(&events), format!("You said: SSN {SSN}, mail {EMAIL}"));

    let upstream_saw = proxy.received();
    assert_eq!(upstream_saw.len(), 2);
    assert!(upstream_saw.iter().all(|body| !body.contains(SSN) && !body.contains(EMAIL) && body.contains("[US_SSN_")), "{upstream_saw:?}");
    assert_eq!(last_user_text(upstream_saw[0].as_bytes()), last_user_text(upstream_saw[1].as_bytes()));

    let (status, blocked) = send_chat(&proxy, r#"{"messages":[{"role":"user","content":"card 4111 1111 1111 1111"}]}"#);
    assert_eq!(status, 403);
    assert!(blocked.contains("CREDIT_CARD") && !blocked.contains("4111"));
    assert_eq!(proxy.received().len(), 2);

    let (status, invalid) = send_chat(&proxy, "{\"messages\": 3}");
    assert_eq!((status, invalid.contains("messages must be an array")), (400, true));

    let (status, _) = proxy.post("/v1/chat/completions", &[], &chat_body(false));
    assert_eq!(status, 401);

    assert!(proxy.sent_only_findings());
    let metrics = proxy.metrics();
    assert!(metrics.contains("qedact_prompt_requests_total{outcome=\"forwarded\",app=\"clinic-chat\"} 2"), "{metrics}");
    assert!(metrics.contains("outcome=\"blocked\"") && metrics.contains("signal=\"prompts\""));
}
