use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use cli::{environment, environment_number, fail};
use http::{Client, Headers, Limits, Request, Responder, Response, Url};
use json::Value;

const USAGE: &str = "mock-llm: an OpenRouter-shaped chat completions endpoint for tests and the demo.

It answers POST /api/v1/chat/completions by echoing the last user message, as a whole reply or,
with \"stream\": true, as server-sent events in small pieces. When the request offers tools it
also calls the first one with the echo as its arguments. It keeps the bodies it received:
GET /received lists them, DELETE /received forgets them. Nothing leaves the machine.

  MOCK_LISTEN    the address to listen on (0.0.0.0:8791)
  MOCK_DELAY_MS  milliseconds to wait before answering, and between streamed pieces (0)
  MOCK_KEEP      bodies kept, the oldest forgotten first (1000)

mock-llm healthcheck exits 0 if the mock on this host answers.";

const STREAMED_PIECE_CHARACTERS: usize = 6;
const DEFAULT_LISTEN: &str = "0.0.0.0:8791";

struct Mock {
    received: Mutex<VecDeque<String>>,
    keep: usize,
    delay: Duration,
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<&str>>().join(" "),
        _ => String::new(),
    }
}

pub fn last_user_text(request: &Value) -> String {
    let messages = request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let last_user = messages.iter().rev().find(|message| message.get("role").and_then(Value::as_str) == Some("user"));
    match last_user.and_then(|message| message.get("content")) {
        Some(content) => content_text(content),
        None => request.get("prompt").and_then(Value::as_str).unwrap_or("").to_string(),
    }
}

fn first_tool_name(request: &Value) -> Option<String> {
    let tools = request.get("tools").and_then(Value::as_array)?;
    tools.first()?.get("function")?.get("name")?.as_str().map(str::to_string)
}

fn tool_arguments(echo: &str) -> String {
    format!("{{\"echo\":{}}}", quoted(echo))
}

fn whole_reply(echo: &str, tool: Option<&str>) -> String {
    let tool_calls = match tool {
        Some(name) => format!(
            ",\"tool_calls\":[{{\"id\":\"call_mock\",\"type\":\"function\",\"function\":{{\"name\":{},\"arguments\":{}}}}}]",
            quoted(name),
            quoted(&tool_arguments(echo))
        ),
        None => String::new(),
    };
    format!(
        "{{\"id\":\"gen-mock\",\"object\":\"chat.completion\",\"model\":\"mock/echo\",\"choices\":[{{\"index\":0,\"message\":{{\"role\":\"assistant\",\"content\":{}{tool_calls}}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":1,\"completion_tokens\":1,\"total_tokens\":2}}}}",
        quoted(&format!("You said: {echo}"))
    )
}

fn delta_event(delta: &str, finish_reason: &str) -> String {
    format!("data: {{\"id\":\"gen-mock\",\"object\":\"chat.completion.chunk\",\"model\":\"mock/echo\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish_reason}}}]}}\n\n")
}

fn pieces(text: &str) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    characters.chunks(STREAMED_PIECE_CHARACTERS).map(|piece| piece.iter().collect()).collect()
}

pub fn streamed_events(echo: &str, tool: Option<&str>) -> Vec<String> {
    let mut events = vec![": OPENROUTER PROCESSING\n\n".to_string()];
    for piece in pieces(&format!("You said: {echo}")) {
        events.push(delta_event(&format!("{{\"content\":{}}}", quoted(&piece)), "null"));
    }
    if let Some(name) = tool {
        events.push(delta_event(&format!("{{\"tool_calls\":[{{\"index\":0,\"id\":\"call_mock\",\"type\":\"function\",\"function\":{{\"name\":{},\"arguments\":\"\"}}}}]}}", quoted(name)), "null"));
        for piece in pieces(&tool_arguments(echo)) {
            events.push(delta_event(&format!("{{\"tool_calls\":[{{\"index\":0,\"function\":{{\"arguments\":{}}}}}]}}", quoted(&piece)), "null"));
        }
    }
    events.push(delta_event("{}", "\"stop\""));
    events.push("data: [DONE]\n\n".to_string());
    events
}

impl Mock {
    fn remember(&self, body: &[u8]) {
        let mut received = self.received.lock().unwrap();
        received.push_back(String::from_utf8_lossy(body).into_owned());
        while received.len() > self.keep {
            received.pop_front();
        }
    }

    fn received_list(&self) -> Response {
        let bodies = Value::Array(self.received.lock().unwrap().iter().map(|body| Value::String(body.clone())).collect());
        Response::new(200, "application/json", json::to_string(&bodies).into_bytes())
    }

    fn answer(&self, request: &Request, responder: &mut Responder) -> Option<Response> {
        match (request.method.as_str(), request.path()) {
            ("POST", "/api/v1/chat/completions") | ("POST", "/v1/chat/completions") => self.chat(request, responder),
            ("GET", "/received") => Some(self.received_list()),
            ("DELETE", "/received") => {
                self.received.lock().unwrap().clear();
                Some(Response::text(200, "forgotten"))
            }
            ("GET", "/api/v1/models") | ("GET", "/v1/models") => Some(Response::new(200, "application/json", b"{\"data\":[{\"id\":\"mock/echo\"}]}".to_vec())),
            ("GET", "/healthz") => Some(Response::text(200, "ok")),
            _ => Some(Response::text(404, "not found")),
        }
    }

    fn chat(&self, request: &Request, responder: &mut Responder) -> Option<Response> {
        self.remember(&request.body);
        let Ok(parsed) = json::parse(&String::from_utf8_lossy(&request.body)) else {
            return Some(Response::new(400, "application/json", b"{\"error\":{\"code\":400,\"message\":\"not JSON\"}}".to_vec()));
        };
        std::thread::sleep(self.delay);
        let echo = last_user_text(&parsed);
        let tool = first_tool_name(&parsed);
        if parsed.get("stream").and_then(Value::as_bool) != Some(true) {
            return Some(Response::new(200, "application/json", whole_reply(&echo, tool.as_deref()).into_bytes()));
        }
        let mut headers = Headers::new();
        headers.add("Content-Type", "text/event-stream");
        responder.start(200, &headers).ok()?;
        for event in streamed_events(&echo, tool.as_deref()) {
            responder.send(event.as_bytes()).ok()?;
            std::thread::sleep(self.delay);
        }
        None
    }
}

fn healthcheck(listen: &str) -> bool {
    let port = listen.rsplit(':').next().unwrap_or("8791");
    let Ok(url) = Url::parse(&format!("http://127.0.0.1:{port}")) else { return false };
    Client::new(&url, Duration::from_secs(5)).send("GET", "/healthz", &Headers::new(), b"").is_ok_and(|response| response.status == 200)
}

fn main() {
    let listen = environment("MOCK_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    match std::env::args().nth(1).as_deref() {
        Some("-h") | Some("--help") => {
            println!("{USAGE}");
            return;
        }
        Some("healthcheck") => std::process::exit(if healthcheck(&listen) { 0 } else { 1 }),
        Some(other) => fail(&format!("unknown argument {other}; see mock-llm --help")),
        None => {}
    }
    let mock = Mock {
        received: Mutex::new(VecDeque::new()),
        keep: environment_number("MOCK_KEEP", 1000),
        delay: Duration::from_millis(environment_number("MOCK_DELAY_MS", 0)),
    };
    println!("mock-llm listening on {listen}");
    let served = http::serve_streaming(&listen, 16, Limits::default(), Duration::from_secs(120), None, |request: &Request, responder: &mut Responder| {
        mock.answer(request, responder)
    });
    if let Err(error) = served {
        fail(&format!("listen on {listen}: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echoes_the_last_user_message_whole_or_in_events_and_calls_the_first_tool() {
        let request = json::parse(r#"{"messages":[{"role":"user","content":"first"},{"role":"assistant","content":"ok"},{"role":"user","content":[{"type":"text","text":"say \"hi\""}]}],"tools":[{"type":"function","function":{"name":"lookup"}}]}"#).unwrap();
        assert_eq!(last_user_text(&request), "say \"hi\"");
        let whole = json::parse(&whole_reply("say \"hi\"", Some("lookup"))).unwrap();
        let message = whole.get("choices").and_then(Value::as_array).unwrap()[0].get("message").unwrap().clone();
        assert_eq!(message.get("content").and_then(Value::as_str), Some("You said: say \"hi\""));
        let arguments = message.get("tool_calls").and_then(Value::as_array).unwrap()[0].get("function").unwrap().get("arguments").and_then(Value::as_str).unwrap().to_string();
        assert_eq!(json::parse(&arguments).unwrap().get("echo").and_then(Value::as_str), Some("say \"hi\""));
        let events = streamed_events("abc", Some("lookup"));
        assert!(events.first().unwrap().starts_with(':') && events.last().unwrap() == "data: [DONE]\n\n");
        let streamed_arguments: String = events
            .iter()
            .filter_map(|event| event.strip_prefix("data: "))
            .filter_map(|payload| json::parse(payload.trim()).ok())
            .filter_map(|chunk| chunk.get("choices")?.as_array()?.first()?.get("delta")?.get("tool_calls")?.as_array()?.first()?.get("function")?.get("arguments")?.as_str().map(str::to_string))
            .collect();
        assert_eq!(streamed_arguments, "{\"echo\":\"abc\"}");
    }
}
