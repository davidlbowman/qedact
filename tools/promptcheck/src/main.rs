use std::collections::BTreeMap;
use std::time::Duration;

use cli::{environment, environment_number, fail, Flags};
use http::{Client, Headers, Url};
use json::Value;
use synth::{Kind, Patient};

const USAGE: &str = "promptcheck [--run-id HEX8] [--patients N] [--proxy URL] [--mock URL]

Sends synthetic chat requests carrying planted PHI through qedact's prompt adapter to mock-llm,
whole and streamed, in every place a request carries text: user messages, text parts, tool call
arguments, tool results, the user field, tool descriptions, metadata, predictions and reasoning.
It fails if any planted value reached mock-llm, or if the replies came back without the originals put in place of their stand-ins.
The environment can also set RUN_ID, PATIENTS, PROXY_URL and MOCK_URL.

Exit status: 0 nothing leaked and every reply was restored, 1 planted PHI reached mock-llm,
2 a request failed or nothing arrived, 3 a reply came back with stand-ins left in it.";

const EXIT_PASSED: i32 = 0;
const EXIT_LEAKED: i32 = 1;
const EXIT_FAILED: i32 = 2;
const EXIT_NOT_RESTORED: i32 = 3;
const TEXT_THAT_MUST_ARRIVE_INTACT: [&str; 3] = ["You help clinic staff with paperwork.", "Please write a reminder for", "What is a normal A1c range?"];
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
        proxy: environment("PROXY_URL").unwrap_or_else(|| "http://localhost:14790".to_string()),
        mock: environment("MOCK_URL").unwrap_or_else(|| "http://localhost:14791".to_string()),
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

fn random_run_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.subsec_nanos() ^ elapsed.as_secs() as u32);
    format!("{:08x}", nanos ^ std::process::id().rotate_left(16))
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}

pub struct Conversation {
    pub body: String,
    pub last_user_text: String,
    pub streams: bool,
}

fn tools() -> &'static str {
    r#"[{"type":"function","function":{"name":"lookup_patient","description":"Finds a patient","parameters":{"type":"object","properties":{"mrn":{"type":"string"}}}}}]"#
}

pub fn conversations(patient: &Patient, streams: bool) -> Vec<Conversation> {
    let name = patient.full_name();
    let reminder = format!(
        "Please write a reminder for {name}, born {}, MRN {}. Call them at {} or write to {}.",
        patient.birth_date_iso(),
        patient.medical_record_number,
        patient.phone,
        patient.email
    );
    let arguments = format!("{{\"mrn\":{},\"name\":{}}}", quoted(&patient.medical_record_number), quoted(&name));
    let tool_result = format!(
        "{{\"patient\":{{\"name\":{},\"ssn\":{},\"dob\":{},\"address\":{},\"member_id\":{}}}}}",
        quoted(&name),
        quoted(&patient.social_security_number),
        quoted(&patient.birth_date_us()),
        quoted(&format!("{}, {}", patient.street, patient.city_state_zip)),
        quoted(&patient.member_id)
    );
    let follow_up = format!("Now draft the appeal for {} at {}, member {}, born {}.", patient.last_name, patient.street, patient.member_id, patient.birth_date_long());
    let pasted_log = format!(
        "Why does this fail?\n2025-03-02T10:15:00Z ERROR eligibility lookup failed for {name} ssn={} from {} zip={}",
        patient.social_security_number, patient.documentation_ip, patient.zip
    );
    let first = format!(
        r#"{{"model":"mock/echo","stream":{streams},"user":{},"tools":{},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
        quoted(&patient.email),
        tools(),
        quoted(TEXT_THAT_MUST_ARRIVE_INTACT[0]),
        quoted(&reminder)
    );
    let second = format!(
        r#"{{"model":"mock/echo","stream":{streams},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}},{{"role":"assistant","content":null,"tool_calls":[{{"id":"call_1","type":"function","function":{{"name":"lookup_patient","arguments":{}}}}}]}},{{"role":"tool","tool_call_id":"call_1","content":{}}},{{"role":"user","content":[{{"type":"text","text":{}}}]}}]}}"#,
        quoted(TEXT_THAT_MUST_ARRIVE_INTACT[0]),
        quoted(&reminder),
        quoted(&arguments),
        quoted(&tool_result),
        quoted(&follow_up)
    );
    let everywhere_else = format!(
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
    let third = format!(
        r#"{{"model":"mock/echo","stream":{streams},"messages":[{{"role":"user","content":{}}},{{"role":"assistant","content":"Sure."}},{{"role":"user","content":{}}}]}}"#,
        quoted(TEXT_THAT_MUST_ARRIVE_INTACT[2]),
        quoted(&pasted_log)
    );
    vec![
        Conversation { body: first, last_user_text: reminder, streams },
        Conversation { body: second, last_user_text: follow_up.clone(), streams },
        Conversation { body: everywhere_else, last_user_text: follow_up.clone(), streams },
        Conversation { body: third, last_user_text: pasted_log, streams },
    ]
}

fn client(url: &str) -> Client {
    let parsed = Url::parse(url).unwrap_or_else(|error| fail(&format!("{url}: {error}")));
    Client::new(&parsed, REQUEST_TIMEOUT)
}

fn json_headers() -> Headers {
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

fn delta_text(choice: &Value, key: &str) -> Option<String> {
    choice.get(key).and_then(Value::as_str).map(str::to_string)
}

fn collect_message(message: &Value, reply: &mut Reply) {
    if let Some(content) = delta_text(message, "content") {
        reply.content.push_str(&content);
    }
    for call in message.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
        if let Some(arguments) = call.get("function").and_then(|function| delta_text(function, "arguments")) {
            reply.tool_arguments.push_str(&arguments);
        }
    }
}

pub fn read_reply(body: &str, streamed: bool) -> Result<Reply, String> {
    let mut reply = Reply::default();
    if !streamed {
        let parsed = json::parse(body).map_err(|_| format!("the reply isn't JSON: {}", body.chars().take(200).collect::<String>()))?;
        let choices = parsed.get("choices").and_then(Value::as_array).ok_or_else(|| format!("the reply has no choices: {}", body.chars().take(200).collect::<String>()))?;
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

fn collect_strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            if let Ok(nested @ (Value::Object(_) | Value::Array(_))) = json::parse(text) {
                collect_strings(&nested, into);
            }
            into.push(text.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| collect_strings(item, into)),
        Value::Object(members) => members.iter().for_each(|(key, member)| {
            into.push(key.clone());
            collect_strings(member, into);
        }),
        Value::Number(number) => into.push(number.clone()),
        _ => {}
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

pub fn contains_value(haystack: &str, value: &str) -> bool {
    let haystack = haystack.to_lowercase();
    let needle = value.to_lowercase();
    let bytes = haystack.as_bytes();
    let mut from = 0;
    while let Some(found) = haystack[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        let bounded_before = start == 0 || !is_word_byte(bytes[start - 1]) || !is_word_byte(needle.as_bytes()[0]);
        let bounded_after = end == bytes.len() || !is_word_byte(bytes[end]) || !is_word_byte(needle.as_bytes()[needle.len() - 1]);
        if bounded_before && bounded_after {
            return true;
        }
        from = start + haystack[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn planted(patients: &[Patient]) -> Vec<(Kind, String)> {
    patients.iter().flat_map(Patient::planted_values).collect()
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

fn main() {
    let options = parse_options();
    let run = options.run_id.to_lowercase();
    let Some(run_number) = synth::parse_run_id(&run) else { fail("the run id must be eight hex digits") };
    let proxy = client(&options.proxy);
    let mock = client(&options.mock);
    if let Err(error) = mock.send("DELETE", "/received", &Headers::new(), b"") {
        println!("FAIL: mock-llm at {} doesn't answer: {error}", options.mock);
        std::process::exit(EXIT_FAILED);
    }
    let patients: Vec<Patient> = (0..options.patients).map(|index| Patient::new(run_number, 0, index)).collect();
    let mut failures = Vec::new();
    let mut unrestored = Vec::new();
    let mut sent = 0;
    for (index, patient) in patients.iter().enumerate() {
        for conversation in conversations(patient, index % 2 == 1) {
            sent += 1;
            let label = format!("patient {index}, {} request {sent}", if conversation.streams { "streamed" } else { "whole" });
            let response = match proxy.send("POST", "/api/v1/chat/completions", &json_headers(), conversation.body.as_bytes()) {
                Ok(response) => response,
                Err(error) => {
                    failures.push(format!("{label}: {error}"));
                    continue;
                }
            };
            let body = String::from_utf8_lossy(&response.body).into_owned();
            if response.status != 200 {
                failures.push(format!("{label}: status {} {}", response.status, body.chars().take(200).collect::<String>()));
                continue;
            }
            match read_reply(&body, conversation.streams) {
                Err(error) => failures.push(format!("{label}: {error}")),
                Ok(reply) => {
                    let expected = format!("You said: {}", conversation.last_user_text);
                    let echoed_arguments = json::parse(&reply.tool_arguments).ok().and_then(|arguments| arguments.get("echo").and_then(Value::as_str).map(str::to_string));
                    if reply.content != expected {
                        unrestored.push(format!("{label}: content came back as {:?}", reply.content));
                    }
                    if conversation.body.contains("\"tools\"") && echoed_arguments.as_deref() != Some(conversation.last_user_text.as_str()) {
                        unrestored.push(format!("{label}: tool call arguments came back as {:?}", reply.tool_arguments));
                    }
                }
            }
        }
    }
    let strings = match received_strings(&mock) {
        Ok(strings) => strings,
        Err(error) => {
            println!("FAIL: {error}");
            std::process::exit(EXIT_FAILED);
        }
    };
    let mut leaked_by_kind: BTreeMap<Kind, (usize, usize)> = BTreeMap::new();
    let mut leaked_any = false;
    for (kind, value) in planted(&patients) {
        let tally = leaked_by_kind.entry(kind).or_insert((0, 0));
        tally.0 += 1;
        if strings.iter().any(|text| contains_value(text, &value)) {
            tally.1 += 1;
            leaked_any = true;
        }
    }
    println!("promptcheck run {run}: {sent} chat requests through {} to {}", options.proxy, options.mock);
    println!("\nPlanted values that reached mock-llm:");
    for (kind, (planted, leaked)) in &leaked_by_kind {
        let mark = if *leaked == 0 { "  " } else { "✗ " };
        println!("  {mark}{:<24} {leaked:>3} of {planted:>3}", kind.label());
    }
    println!("\nText that isn't PHI, which should arrive intact:");
    for text in TEXT_THAT_MUST_ARRIVE_INTACT {
        let mark = if strings.iter().any(|received| received.contains(text)) { "  kept     " } else { "  MISSING  " };
        println!("{mark}{text}");
    }
    for failure in &failures {
        println!("  request failed: {failure}");
    }
    for problem in unrestored.iter().take(5) {
        println!("  not restored: {problem}");
    }
    let (verdict, status) = if strings.is_empty() || !failures.is_empty() {
        ("FAIL: requests failed or nothing reached mock-llm, so nothing was checked", EXIT_FAILED)
    } else if leaked_any {
        ("FAIL: planted PHI reached the model", EXIT_LEAKED)
    } else if !unrestored.is_empty() {
        ("FAIL: replies came back with stand-ins in place of the originals", EXIT_NOT_RESTORED)
    } else {
        ("PASS: no planted PHI reached the model, and every reply came back with its originals", EXIT_PASSED)
    };
    println!("\n{verdict}");
    std::process::exit(status);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_values_only_as_whole_words() {
        assert!(contains_value("call (202) 555-0142 today", "(202) 555-0142"));
        assert!(contains_value("Ada Okafor", "ada okafor"));
        assert!(!contains_value("[US_ZIP_CODE_123456]", "12345"));
        assert!(contains_value("zip=12345", "12345"));
    }

    #[test]
    fn every_conversation_is_json_and_plants_every_kind() {
        let patient = Patient::new(7, 0, 1);
        let bodies: Vec<String> = conversations(&patient, true).into_iter().map(|conversation| conversation.body).collect();
        let mut strings = Vec::new();
        for body in &bodies {
            collect_strings(&json::parse(body).unwrap(), &mut strings);
        }
        for (kind, value) in patient.planted_values() {
            assert!(strings.iter().any(|text| contains_value(text, &value)), "{} {value} isn't planted", kind.label());
        }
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
