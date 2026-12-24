use http::{Headers, Request, Responder, Response};
use json::{quoted, Value};
use prompt_redaction::request::{PromptRedaction, ATTACHMENT_ENTITY};
use prompt_testing::{assert_hides_ssn, redact, restored_stream, stand_in_of, Proxy, EMAIL, SSN};

use crate::format;

const API_KEY: (&str, &str) = ("X-Api-Key", "test-key");

fn request(live: bool) -> String {
    format!(r#"{{"engine":"m","live":{live},"turns":[{{"speaker":"clinician","parts":[{{"kind":"words","words":"SSN {SSN}, mail {EMAIL}"}}]}}]}}"#)
}

fn asked(request: &str) -> String {
    let request = json::parse(request).unwrap();
    let turns = request.get("turns").and_then(Value::as_array).unwrap();
    let parts = turns[0].get("parts").and_then(Value::as_array).unwrap();
    parts[0].get("words").and_then(Value::as_str).unwrap().to_string()
}

fn event(name: &str, members: &str) -> String {
    format!("event: {name}\ndata: {{\"event\":\"{name}\",{members}}}\n\n")
}

fn streamed_reply(reply: &str, characters_at_once: usize) -> String {
    let characters: Vec<char> = reply.chars().collect();
    let mut events = event("reply_start", "\"engine\":\"m\"");
    for piece in characters.chunks(characters_at_once) {
        events.push_str(&event("part_piece", &format!("\"part\":0,\"piece\":{{\"words\":{}}}", quoted(&piece.iter().collect::<String>()))));
    }
    events + &event("part_end", "\"part\":0") + &event("reply_end", "\"because\":\"done\"")
}

fn payloads(events: &str) -> Vec<Value> {
    events.lines().filter_map(|line| line.strip_prefix("data: ")).map(|payload| json::parse(payload).unwrap()).collect()
}

fn joined(events: &str, part: u64, member: &str) -> String {
    let pieces = payloads(events).into_iter().filter(|event| event.get("part").and_then(Value::as_u64) == Some(part));
    pieces.filter_map(|event| event.get("piece").and_then(|piece| piece.get(member)).and_then(Value::as_str).map(str::to_string)).collect()
}

fn event_names(events: &str) -> Vec<&str> {
    events.lines().filter_map(|line| line.strip_prefix("event: ")).collect()
}

fn answer(request: &Request, responder: &mut Responder) -> Option<Response> {
    if request.headers.get(API_KEY.0) != Some(API_KEY.1) {
        return Some(Response::new(401, "application/json", b"{\"problem\":{\"status\":401}}".to_vec()));
    }
    let body = String::from_utf8(request.body.clone()).unwrap();
    let reply = format!("You said: {}", asked(&body));
    if !body.contains("\"live\":true") {
        return Some(Response::new(200, "application/json", format!("{{\"reply\":{}}}", quoted(&reply)).into_bytes()));
    }
    let mut headers = Headers::new();
    headers.add("Content-Type", "text/event-stream");
    responder.start(200, &headers).ok()?;
    responder.send(streamed_reply(&reply, 4).as_bytes()).ok()?;
    None
}

fn redacted() -> PromptRedaction<'static> {
    redact(&format(), &request(true))
}

#[test]
fn the_format_has_no_problems() {
    assert_eq!(format().problems(), Vec::<String>::new());
}

#[test]
fn every_text_is_scanned_declared_or_not() {
    for members in [
        r#""turns":[{"speaker":"clinician","parts":[{"kind":"words","words":"SSN"}]}]"#,
        r#""turns":[{"speaker":"clinician","parts":[{"kind":"words","words":"hi","aside":"SSN"}]}]"#,
        r#""turns":[],"instructions":"SSN""#,
        r#""turns":[],"caller_id":"SSN""#,
        r#""turns":[],"a_field_added_next_year":{"deeper":["SSN"]}"#,
    ] {
        assert_hides_ssn(&format(), &format!("{{{members}}}"));
    }
}

#[test]
fn a_part_that_is_not_text_counts_as_an_attachment_known_or_not() {
    for (part, field) in [
        (r#"{"kind":"picture","picture":{"bytes":"AAAA"}}"#, "turns[].parts[picture]"),
        (r#"{"kind":"words","words":"hi","picture":{"bytes":"AAAA"}}"#, "turns[].parts[picture]"),
        (r#"{"kind":"hologram","light":"AAAA"}"#, "turns[].parts[other]"),
        (r#"{"words":"no kind"}"#, "turns[].parts[other]"),
    ] {
        let redaction = redact(&format(), &format!(r#"{{"turns":[{{"parts":[{part}]}}]}}"#));
        assert_eq!(redaction.blocked, vec![ATTACHMENT_ENTITY.to_string()], "{part}");
        assert!(redaction.findings.keys().any(|key| key.field == field), "{part}");
    }
}

#[test]
fn restores_a_stream_of_named_events_however_it_is_cut() {
    let redaction = redacted();
    let reply = format!("SSN {} it is, once more {}", stand_in_of(&redaction, "US_SSN"), stand_in_of(&redaction, "US_SSN"));
    for (characters_at_once, bytes_at_once) in [(1, 7), (5, 13), (1000, 1000)] {
        let restored = restored_stream(&format(), &redaction, &streamed_reply(&reply, characters_at_once), bytes_at_once);
        assert_eq!(joined(&restored, 0, "words"), format!("SSN {SSN} it is, once more {SSN}"));
        assert!(!restored.contains("US_SSN"), "{restored}");
    }
}

#[test]
fn text_still_held_at_the_end_of_a_part_goes_in_an_event_of_its_own_before_it() {
    let redaction = redacted();
    let restored = restored_stream(&format(), &redaction, &streamed_reply("an open bracket [US_S", 1000), 1000);
    assert_eq!(event_names(&restored), ["reply_start", "part_piece", "part_piece", "part_end", "reply_end"]);
    assert_eq!(joined(&restored, 0, "words"), "an open bracket [US_S");
}

#[test]
fn parts_streamed_side_by_side_are_restored_apart_and_json_stays_json() {
    let redaction = redacted();
    let stand_in = stand_in_of(&redaction, "US_SSN");
    let (head, tail) = stand_in.split_at(6);
    let piece = |part: u64, member: &str, text: &str| event("part_piece", &format!("\"part\":{part},\"piece\":{{\"{member}\":{}}}", quoted(text)));
    let upstream = [piece(0, "words", head), piece(1, "inputs", &format!("{{\"ssn\":\"{head}")), piece(0, "words", tail), piece(1, "inputs", &format!("{tail}\"}}"))].concat();
    let restored = restored_stream(&format(), &redaction, &upstream, 11);
    assert_eq!(joined(&restored, 0, "words"), SSN);
    assert_eq!(json::parse(&joined(&restored, 1, "inputs")).unwrap().get("ssn").and_then(Value::as_str), Some(SSN));
}

#[test]
fn the_proxy_serves_the_format_and_answers_in_its_error_shape() {
    let proxy = Proxy::start(format(), 19393, "/v2", "[prompts]\nblock = ['CREDIT_CARD']\n", answer);
    let said = format!("You said: SSN {SSN}, mail {EMAIL}");

    let (status, whole) = proxy.post("/v2/replies", &[API_KEY, ("X-App", "ward-notes")], &request(false));
    assert_eq!((status, json::parse(&whole).unwrap().get("reply").and_then(Value::as_str)), (200, Some(said.as_str())));
    let (status, events) = proxy.post("/v2/replies", &[API_KEY], &request(true));
    assert_eq!((status, joined(&events, 0, "words")), (200, said));
    assert!(proxy.received().iter().all(|body| !body.contains(SSN) && !body.contains(EMAIL)));

    let (status, blocked) = proxy.post("/v2/replies", &[API_KEY], r#"{"turns":[],"instructions":"card 4111 1111 1111 1111"}"#);
    assert!(status == 403 && blocked.starts_with("{\"problem\":") && blocked.contains("CREDIT_CARD") && !blocked.contains("4111"), "{blocked}");
    let (status, malformed) = proxy.post("/v2/replies", &[API_KEY], r#"{"turns":3}"#);
    assert!(status == 400 && malformed.contains("not a request for a reply: turns must be an array"), "{malformed}");
    assert_eq!(proxy.post("/api/v1/chat/completions", &[API_KEY], &request(false)).0, 404);
    assert_eq!(proxy.received().len(), 2);
    assert!(proxy.sent_only_findings() && proxy.metrics().contains("app=\"ward-notes\""));
}
