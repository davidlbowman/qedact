use std::time::Duration;

use cli::{environment, environment_number, environment_or, fail, Flags};
use http::{Client, Headers};
use json::{quoted, Value};
use leaks::{client_for, collect_strings, exit_with, print_text_that_must_arrive_intact, LeakTally, EXIT_FAILED, EXIT_LEAKED, EXIT_PASSED};
use synth::{random_run_id, Patient};

const USAGE: &str = "promptcheck [--run-id HEX8] [--patients N] [--proxy URL] [--mock URL]

Sends synthetic chat requests carrying planted PHI through qedact's prompt adapter to mock-llm,
whole and streamed, in every place a request carries text: user messages, text parts, tool call
arguments, tool results, the user field, tool descriptions, metadata, predictions and reasoning.
It fails if any planted value reached mock-llm, or if the replies came back without the originals put in place of their stand-ins.
The environment can also set RUN_ID, PATIENTS, PROXY_URL and MOCK_URL.

Exit status: 0 nothing leaked and every reply was restored, 1 planted PHI reached mock-llm,
2 a request failed or nothing arrived, 3 a reply came back with stand-ins left in it.";

const EXIT_NOT_RESTORED: i32 = 3;
const SYSTEM_PROMPT: &str = "You help clinic staff with paperwork.";
const REMINDER_REQUEST: &str = "Please write a reminder for";
const QUESTION_WITHOUT_PHI: &str = "What is a normal A1c range?";
const TEXT_THAT_MUST_ARRIVE_INTACT: [&str; 3] = [SYSTEM_PROMPT, REMINDER_REQUEST, QUESTION_WITHOUT_PHI];
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

struct Options {
    run_id: String,
    patients: u32,
    proxy: String,
    mock: String,
}

fn parse_options() -> Options {
    let mut options = Options {
        run_id: environment("RUN_ID").unwrap_or_else(random_run_id),
        patients: environment_number("PATIENTS", 8),
        proxy: environment_or("PROXY_URL", "http://localhost:14790"),
        mock: environment_or("MOCK_URL", "http://localhost:14791"),
    };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--run-id" => options.run_id = flags.value(&flag),
            "--patients" => options.patients = flags.number(&flag),
            "--proxy" => options.proxy = flags.value(&flag),
            "--mock" => options.mock = flags.value(&flag),
            _ => flags.unknown(&flag),
        }
    }
    options
}

pub struct Conversation {
    pub body: String,
    pub last_user_text: String,
    pub streams: bool,
}

const TOOLS: &str =
    r#"[{"type":"function","function":{"name":"lookup_patient","description":"Finds a patient","parameters":{"type":"object","properties":{"mrn":{"type":"string"}}}}}]"#;

pub fn conversations(patient: &Patient, streams: bool) -> Vec<Conversation> {
    let name = patient.full_name();
    let reminder = format!(
        "{REMINDER_REQUEST} {name}, born {}, MRN {}. Call them at {} or write to {}.",
        patient.birth_date.iso(),
        patient.medical_record_number,
        patient.phone,
        patient.email
    );
    let arguments = format!("{{\"mrn\":{},\"name\":{}}}", quoted(&patient.medical_record_number), quoted(&name));
    let tool_result = format!(
        "{{\"patient\":{{\"name\":{},\"ssn\":{},\"dob\":{},\"address\":{},\"member_id\":{}}}}}",
        quoted(&name),
        quoted(&patient.social_security_number),
        quoted(&patient.birth_date.us()),
        quoted(&format!("{}, {}", patient.street, patient.city_state_zip)),
        quoted(&patient.member_id)
    );
    let follow_up = format!("Now draft the appeal for {} at {}, member {}, born {}.", patient.last_name, patient.street, patient.member_id, patient.birth_date.long());
    let pasted_log = format!(
        "Why does this fail?\n2025-03-02T10:15:00Z ERROR eligibility lookup failed for {name} ssn={} from {} zip={}",
        patient.social_security_number, patient.documentation_ip, patient.zip
    );
    let offering_tools = format!(
        r#"{{"model":"mock/echo","stream":{streams},"user":{},"tools":{},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
        quoted(&patient.email),
        TOOLS,
        quoted(SYSTEM_PROMPT),
        quoted(&reminder)
    );
    let after_a_tool_result = format!(
        r#"{{"model":"mock/echo","stream":{streams},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}},{{"role":"assistant","content":null,"tool_calls":[{{"id":"call_1","type":"function","function":{{"name":"lookup_patient","arguments":{}}}}}]}},{{"role":"tool","tool_call_id":"call_1","content":{}}},{{"role":"user","content":[{{"type":"text","text":{}}}]}}]}}"#,
        quoted(SYSTEM_PROMPT),
        quoted(&reminder),
        quoted(&arguments),
        quoted(&tool_result),
        quoted(&follow_up)
    );
    let in_every_other_field = format!(
        r#"{{"model":"mock/echo","stream":{streams},"metadata":{{"patient":{}}},"session_id":{},"stop":[{}],"prediction":{{"type":"content","content":{}}},"response_format":{{"type":"json_schema","json_schema":{{"name":"letter","description":{},"schema":{{"type":"object"}}}}}},"tools":[{{"type":"function","function":{{"name":"lookup_patient","description":{},"parameters":{{"type":"object"}}}}}}],"messages":[{{"role":"assistant","content":"Sure.","refusal":{},"reasoning":{},"reasoning_details":[{{"type":"reasoning.text","text":{}}}]}},{{"role":"user","content":{}}}]}}"#,
        quoted(&format!("Patient {name}")),
        quoted(&patient.email),
        quoted(&patient.social_security_number),
        quoted(&reminder),
        quoted(&format!("A letter to {name}, MRN {}", patient.medical_record_number)),
        quoted(&format!("Finds a patient, as {name}, SSN {}", patient.social_security_number)),
        quoted(&reminder),
        quoted(&reminder),
        quoted(&follow_up),
        quoted(&follow_up)
    );
    let pasting_a_log = format!(
        r#"{{"model":"mock/echo","stream":{streams},"messages":[{{"role":"user","content":{}}},{{"role":"assistant","content":"Sure."}},{{"role":"user","content":{}}}]}}"#,
        quoted(QUESTION_WITHOUT_PHI),
        quoted(&pasted_log)
    );
    vec![
        Conversation { body: offering_tools, last_user_text: reminder, streams },
        Conversation { body: after_a_tool_result, last_user_text: follow_up.clone(), streams },
        Conversation { body: in_every_other_field, last_user_text: follow_up.clone(), streams },
        Conversation { body: pasting_a_log, last_user_text: pasted_log, streams },
    ]
}

fn excerpt(body: &str) -> String {
    body.chars().take(200).collect()
}

fn request_headers() -> Headers {
    let mut headers = Headers::new();
    headers.add("Content-Type", "application/json");
    headers.add("Authorization", "Bearer promptcheck-not-a-real-key");
    headers.add("X-Title", "promptcheck");
    headers
}

#[derive(Default)]
pub struct Reply {
    pub content: String,
    pub tool_arguments: String,
}

fn text_member(message: &Value, key: &str) -> Option<String> {
    message.get(key).and_then(Value::as_str).map(str::to_string)
}

fn collect_message(message: &Value, reply: &mut Reply) {
    if let Some(content) = text_member(message, "content") {
        reply.content.push_str(&content);
    }
    for call in message.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
        if let Some(arguments) = call.get("function").and_then(|function| text_member(function, "arguments")) {
            reply.tool_arguments.push_str(&arguments);
        }
    }
}

pub fn read_reply(body: &str, streamed: bool) -> Result<Reply, String> {
    let mut reply = Reply::default();
    if !streamed {
        let parsed = json::parse(body).map_err(|_| format!("the reply isn't JSON: {}", excerpt(body)))?;
        let choices = parsed.get("choices").and_then(Value::as_array).ok_or_else(|| format!("the reply has no choices: {}", excerpt(body)))?;
        for choice in choices {
            if let Some(message) = choice.get("message") {
                collect_message(message, &mut reply);
            }
        }
        return Ok(reply);
    }
    let mut finished = false;
    for line in body.lines() {
        let Some(payload) = line.strip_prefix("data:").map(str::trim) else { continue };
        if payload == "[DONE]" {
            finished = true;
            continue;
        }
        let chunk = json::parse(payload).map_err(|_| format!("an event isn't JSON: {payload}"))?;
        for choice in chunk.get("choices").and_then(Value::as_array).into_iter().flatten() {
            if let Some(delta) = choice.get("delta") {
                collect_message(delta, &mut reply);
            }
        }
    }
    if finished {
        Ok(reply)
    } else {
        Err("the stream ended without data: [DONE]".to_string())
    }
}

fn received_strings(mock: &Client) -> Result<Vec<String>, String> {
    let response = mock.send("GET", "/received", &Headers::new(), b"").map_err(|error| format!("mock-llm: {error}"))?;
    let bodies = json::parse(&String::from_utf8_lossy(&response.body)).map_err(|_| "mock-llm's /received isn't JSON".to_string())?;
    let mut strings = Vec::new();
    for body in bodies.as_array().cloned().unwrap_or_default() {
        let text = body.as_str().unwrap_or("").to_string();
        match json::parse(&text) {
            Ok(parsed) => collect_strings(&parsed, &mut strings),
            Err(_) => strings.push(text),
        }
    }
    Ok(strings)
}

fn exchange(proxy: &Client, conversation: &Conversation) -> Result<Reply, String> {
    let response = proxy.send("POST", "/api/v1/chat/completions", &request_headers(), conversation.body.as_bytes()).map_err(|error| error.to_string())?;
    let body = String::from_utf8_lossy(&response.body).into_owned();
    if response.status != 200 {
        return Err(format!("status {} {}", response.status, excerpt(&body)));
    }
    read_reply(&body, conversation.streams)
}

fn restoration_problems(conversation: &Conversation, reply: &Reply) -> Vec<String> {
    let mut problems = Vec::new();
    if reply.content != format!("You said: {}", conversation.last_user_text) {
        problems.push(format!("content came back as {:?}", reply.content));
    }
    let echoed_arguments = json::parse(&reply.tool_arguments).ok().and_then(|arguments| text_member(&arguments, "echo"));
    if conversation.body.contains("\"tools\"") && echoed_arguments.as_deref() != Some(conversation.last_user_text.as_str()) {
        problems.push(format!("tool call arguments came back as {:?}", reply.tool_arguments));
    }
    problems
}

#[derive(Default)]
struct Exchanges {
    sent: usize,
    failures: Vec<String>,
    unrestored: Vec<String>,
}

fn send_conversations(proxy: &Client, patients: &[Patient]) -> Exchanges {
    let mut exchanges = Exchanges::default();
    for (index, patient) in patients.iter().enumerate() {
        for conversation in conversations(patient, index % 2 == 1) {
            exchanges.sent += 1;
            let label = format!("patient {index}, {} request {}", if conversation.streams { "streamed" } else { "whole" }, exchanges.sent);
            match exchange(proxy, &conversation) {
                Ok(reply) => exchanges.unrestored.extend(restoration_problems(&conversation, &reply).iter().map(|problem| format!("{label}: {problem}"))),
                Err(error) => exchanges.failures.push(format!("{label}: {error}")),
            }
        }
    }
    exchanges
}

fn main() {
    let options = parse_options();
    let run = options.run_id.to_lowercase();
    let run_number = synth::parse_run_id(&run).unwrap_or_else(|error| fail(&error));
    let proxy = client_for(&options.proxy, REQUEST_TIMEOUT);
    let mock = client_for(&options.mock, REQUEST_TIMEOUT);
    if let Err(error) = mock.send("DELETE", "/received", &Headers::new(), b"") {
        println!("FAIL: mock-llm at {} doesn't answer: {error}", options.mock);
        std::process::exit(EXIT_FAILED);
    }
    let patients: Vec<Patient> = synth::patients(run_number, 0, options.patients).collect();
    let Exchanges { sent, failures, unrestored } = send_conversations(&proxy, &patients);
    let strings = received_strings(&mock).unwrap_or_else(|error| {
        println!("FAIL: {error}");
        std::process::exit(EXIT_FAILED)
    });
    let leaks = LeakTally::count(&patients, &strings);
    println!("promptcheck run {run}: {sent} chat requests through {} to {}", options.proxy, options.mock);
    println!("\nPlanted values that reached mock-llm:");
    leaks.print();
    print_text_that_must_arrive_intact(&TEXT_THAT_MUST_ARRIVE_INTACT, |text| strings.iter().any(|received| received.contains(text)));
    failures.iter().for_each(|failure| println!("  request failed: {failure}"));
    unrestored.iter().take(5).for_each(|problem| println!("  not restored: {problem}"));
    let (verdict, status) = if strings.is_empty() || !failures.is_empty() {
        ("FAIL: requests failed or nothing reached mock-llm, so nothing was checked", EXIT_FAILED)
    } else if leaks.any() {
        ("FAIL: planted PHI reached the model", EXIT_LEAKED)
    } else if !unrestored.is_empty() {
        ("FAIL: replies came back with stand-ins in place of the originals", EXIT_NOT_RESTORED)
    } else {
        ("PASS: no planted PHI reached the model, and every reply came back with its originals", EXIT_PASSED)
    };
    exit_with(verdict, status)
}

#[cfg(test)]
mod tests {
    use leaks::values_missing_from;

    use super::*;

    #[test]
    fn every_conversation_is_json_and_plants_every_kind() {
        let patient = Patient::new(7, 0, 1);
        let bodies: Vec<String> = conversations(&patient, true).into_iter().map(|conversation| conversation.body).collect();
        let mut strings = Vec::new();
        for body in &bodies {
            collect_strings(&json::parse(body).unwrap(), &mut strings);
        }
        assert_eq!(values_missing_from(&strings, &patient), vec![]);
    }

    #[test]
    fn reads_whole_and_streamed_replies() {
        let whole = read_reply(r#"{"choices":[{"message":{"content":"hi","tool_calls":[{"function":{"arguments":"{}"}}]}}]}"#, false).unwrap();
        assert_eq!((whole.content.as_str(), whole.tool_arguments.as_str()), ("hi", "{}"));
        let streamed = read_reply(": keep-alive\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"h\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"i\"}}]}\n\ndata: [DONE]\n\n", true).unwrap();
        assert_eq!(streamed.content, "hi");
        assert!(read_reply("data: {\"choices\":[]}\n\n", true).is_err());
    }
}
