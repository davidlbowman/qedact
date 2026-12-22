use engine::{Detector, Policy};
use findings::prompt_rules::PromptRules;
use findings::{Action, Mode};
use json::Value;

use crate::chat::{redact_chat, Caller, ChatError, ChatRedaction, Inspection, ATTACHMENT_ENTITY};
use crate::response::{restore_body, SseRestorer};
use crate::stand_ins::StandInKey;

const SSN: &str = "536-22-8814";
const EMAIL: &str = "ada.okafor@example.org";
const PHONE: &str = "(907) 555-0122";

fn key() -> StandInKey {
    StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap()
}

fn redact_with(body: &str, rules: &PromptRules, mode: Mode) -> Result<ChatRedaction, ChatError> {
    let detector = Detector::patterns_only(100);
    let policy = Policy::parse("[keys]\nredact = ['patient']\n").unwrap();
    let key = key();
    let inspection = Inspection { policy: &policy, detector: &detector, rules, mode, key: &key, caller: Caller { app: "clinic-chat", instance: "qedact-0" } };
    redact_chat(body.as_bytes(), &inspection)
}

fn redact(body: &str) -> ChatRedaction {
    redact_with(body, &PromptRules::default(), Mode::Redact).unwrap()
}

fn chat_request() -> String {
    format!(
        r#"{{"model":"openai/gpt-4o","stream":true,"user":"{EMAIL}","temperature":0.2,"messages":[
            {{"role":"system","content":"You help clinic staff."}},
            {{"role":"user","content":"Patient SSN {SSN}, call {PHONE} or mail {EMAIL}"}},
            {{"role":"user","content":[{{"type":"text","text":"again: {SSN}"}},{{"type":"text","text":"nothing here"}}]}},
            {{"role":"assistant","content":null,"tool_calls":[{{"id":"call_1","type":"function","function":{{"name":"lookup","arguments":"{{\"ssn\":\"{SSN}\",\"limit\":3}}"}}}}]}},
            {{"role":"tool","tool_call_id":"call_1","content":"{{\"patient\":{{\"id\":48213977}},\"email\":\"{EMAIL}\"}}"}}
        ]}}"#
    )
}

#[test]
fn stands_in_for_phi_in_every_place_a_chat_request_carries_text() {
    let redaction = redact(&chat_request());
    let forwarded = String::from_utf8(redaction.body.clone()).unwrap();
    for value in [SSN, EMAIL, PHONE, "48213977"] {
        assert!(!forwarded.contains(value), "{value} reached upstream: {forwarded}");
    }
    let request = json::parse(&forwarded).unwrap();
    assert_eq!(request.get("model").and_then(Value::as_str), Some("openai/gpt-4o"));
    assert_eq!(request.get("temperature"), Some(&Value::Number("0.2".to_string())));
    let messages = request.get("messages").and_then(Value::as_array).unwrap();
    let user_text = messages[1].get("content").and_then(Value::as_str).unwrap();
    let again = messages[2].get("content").and_then(Value::as_array).unwrap()[0].get("text").and_then(Value::as_str).unwrap();
    let ssn_tag = user_text.split_whitespace().find(|word| word.starts_with("[US_SSN_")).unwrap().trim_end_matches(',');
    assert!(again.contains(ssn_tag), "{again} should reuse {ssn_tag}");
    let arguments = messages[3].get("tool_calls").and_then(Value::as_array).unwrap()[0].get("function").unwrap().get("arguments").and_then(Value::as_str).unwrap();
    let parsed_arguments = json::parse(arguments).unwrap();
    assert_eq!(parsed_arguments.get("ssn").and_then(Value::as_str), Some(ssn_tag));
    assert_eq!(parsed_arguments.get("limit"), Some(&Value::Number("3".to_string())));
    let user = request.get("user").and_then(Value::as_str).unwrap();
    assert!(user.starts_with("EMAIL_ADDRESS_") && !user.contains('['), "{user}");
    assert!(json::parse(messages[4].get("content").and_then(Value::as_str).unwrap()).is_ok());
    assert!(redaction.streams && redaction.blocked.is_empty());
    assert!(redaction.findings.keys().all(|key| key.action == Action::Redacted && key.signal == "prompts" && key.service == "clinic-chat"));
    assert!(redaction.findings.keys().any(|key| key.field == "messages[tool].content" && key.detector == crate::scan::SENSITIVE_KEY_DETECTOR));
    assert!(redaction.findings.keys().any(|key| key.field == "messages[assistant].tool_calls[].arguments" && key.entity == "US_SSN"));
}

#[test]
fn a_request_without_phi_is_forwarded_byte_for_byte() {
    let body = r#"{"model":"x", "messages":[{"role":"user","content":"What is a normal A1c?"}]}"#;
    let redaction = redact(body);
    assert_eq!(redaction.body, body.as_bytes().to_vec());
    assert!(redaction.findings.is_empty() && redaction.restoration.is_empty());
}

#[test]
fn blocks_what_the_policy_blocks_naming_entities_but_not_values() {
    let rules = PromptRules::from_policy("[prompts]\nblock = ['US_SSN']\n").unwrap();
    let redaction = redact_with(&chat_request(), &rules, Mode::Redact).unwrap();
    assert_eq!(redaction.blocked, vec!["US_SSN".to_string()]);
    assert!(redaction.body.is_empty());
    assert!(redaction.findings.keys().all(|key| key.action == Action::Blocked));
    let with_image = r#"{"messages":[{"role":"user","content":[{"type":"text","text":"see"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}]}"#;
    let blocked = redact_with(with_image, &PromptRules::default(), Mode::Redact).unwrap();
    assert_eq!(blocked.blocked, vec![ATTACHMENT_ENTITY.to_string()]);
    let passing = PromptRules::from_policy("[prompts]\nattachments = 'pass'\n").unwrap();
    let passed = redact_with(with_image, &passing, Mode::Redact).unwrap();
    assert!(passed.blocked.is_empty());
    assert!(passed.findings.keys().any(|key| key.entity == ATTACHMENT_ENTITY && key.action == Action::Flagged && key.field == "messages[user].content[image_url]"));
}

#[test]
fn flag_mode_and_flagged_entities_pass_through_unchanged_but_are_reported() {
    let body = chat_request();
    let flagged = redact_with(&body, &PromptRules::default(), Mode::Flag).unwrap();
    assert_eq!(flagged.body, body.as_bytes().to_vec());
    assert!(!flagged.findings.is_empty() && flagged.findings.keys().all(|key| key.action == Action::Flagged));
    let rules = PromptRules::from_policy("[prompts]\nflag = ['EMAIL_ADDRESS']\n").unwrap();
    let partly = String::from_utf8(redact_with(&body, &rules, Mode::Redact).unwrap().body).unwrap();
    assert!(partly.contains(EMAIL) && !partly.contains(SSN));
}

#[test]
fn refuses_what_is_not_a_chat_request() {
    assert_eq!(redact_with("not json", &PromptRules::default(), Mode::Redact).err(), Some(ChatError::NotJson));
    assert!(matches!(redact_with("[1]", &PromptRules::default(), Mode::Redact), Err(ChatError::NotAChatRequest(_))));
    assert!(matches!(redact_with(r#"{"messages":"hi"}"#, &PromptRules::default(), Mode::Redact), Err(ChatError::NotAChatRequest(_))));
    assert!(redact_with(r#"{"prompt":"mail ada.okafor@example.org"}"#, &PromptRules::default(), Mode::Redact).is_ok());
}

fn tag_of(forwarded: &str, prefix: &str) -> String {
    let start = forwarded.find(prefix).unwrap();
    let end = start + forwarded[start..].find(']').unwrap() + 1;
    forwarded[start..end].to_string()
}

#[test]
fn restores_originals_in_a_whole_reply_including_tool_call_arguments() {
    let redaction = redact(&chat_request());
    let forwarded = String::from_utf8(redaction.body.clone()).unwrap();
    let ssn_tag = tag_of(&forwarded, "[US_SSN_");
    let reply = format!(
        r#"{{"id":"gen-1","choices":[{{"index":0,"message":{{"role":"assistant","content":"SSN {ssn_tag} is on file","tool_calls":[{{"id":"c","type":"function","function":{{"name":"f","arguments":"{{\"ssn\":\"{ssn_tag}\"}}"}}}}]}},"finish_reason":"stop"}}]}}"#
    );
    let restored = String::from_utf8(restore_body(reply.as_bytes(), &redaction.restoration)).unwrap();
    let parsed = json::parse(&restored).unwrap();
    let message = parsed.get("choices").and_then(Value::as_array).unwrap()[0].get("message").unwrap();
    assert_eq!(message.get("content").and_then(Value::as_str), Some(format!("SSN {SSN} is on file").as_str()));
    let arguments = message.get("tool_calls").and_then(Value::as_array).unwrap()[0].get("function").unwrap().get("arguments").and_then(Value::as_str).unwrap();
    assert_eq!(json::parse(arguments).unwrap().get("ssn").and_then(Value::as_str), Some(SSN));
}

fn sse_event(content: &str) -> String {
    let mut quoted = String::new();
    json::write_string(&mut quoted, content);
    format!("data: {{\"id\":\"gen-1\",\"object\":\"chat.completion.chunk\",\"model\":\"m\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{quoted}}},\"finish_reason\":null}}]}}\n\n")
}

fn streamed_content(output: &str) -> String {
    let mut content = String::new();
    for line in output.lines() {
        let Some(payload) = line.strip_prefix("data: ") else { continue };
        let Ok(chunk) = json::parse(payload) else { continue };
        for choice in chunk.get("choices").and_then(Value::as_array).into_iter().flatten() {
            if let Some(text) = choice.get("delta").and_then(|delta| delta.get("content")).and_then(Value::as_str) {
                content.push_str(text);
            }
        }
    }
    content
}

#[test]
fn restores_stand_ins_split_across_server_sent_events() {
    let redaction = redact(&chat_request());
    let forwarded = String::from_utf8(redaction.body.clone()).unwrap();
    let ssn_tag = tag_of(&forwarded, "[US_SSN_");
    let reply = format!("Your SSN {ssn_tag} and {ssn_tag} match.");
    let characters: Vec<char> = reply.chars().collect();
    let mut upstream = String::from(": OPENROUTER PROCESSING\n\n");
    for piece in characters.chunks(5) {
        upstream.push_str(&sse_event(&piece.iter().collect::<String>()));
    }
    upstream.push_str("data: [DONE]\n\n");
    let mut restorer = SseRestorer::new(&redaction.restoration);
    let mut output = Vec::new();
    for bytes in upstream.as_bytes().chunks(13) {
        output.extend(restorer.push(bytes));
    }
    output.extend(restorer.finish());
    let output = String::from_utf8(output).unwrap();
    assert!(output.starts_with(": OPENROUTER PROCESSING\n"));
    assert!(output.trim_end().ends_with("data: [DONE]"));
    assert_eq!(streamed_content(&output), format!("Your SSN {SSN} and {SSN} match."));
    assert!(!output.contains("US_SSN_"));
}

#[test]
fn a_stand_in_cut_off_by_the_finish_is_still_put_back() {
    let redaction = redact(&chat_request());
    let forwarded = String::from_utf8(redaction.body.clone()).unwrap();
    let ssn_tag = tag_of(&forwarded, "[US_SSN_");
    let (head, tail) = ssn_tag.split_at(5);
    let upstream = format!(
        "{}{}data: {{\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n",
        sse_event(&format!("ends {head}")),
        sse_event(tail)
    );
    let mut restorer = SseRestorer::new(&redaction.restoration);
    let mut output = restorer.push(upstream.as_bytes());
    output.extend(restorer.finish());
    assert_eq!(streamed_content(&String::from_utf8(output).unwrap()), format!("ends {SSN}"));
}
