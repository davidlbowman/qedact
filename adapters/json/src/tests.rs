use findings::Mode;
use json::Value;
use prompt_redaction::stand_ins::StandInKey;
use service_testing::{serve, service, Serving};

use crate::{JsonAdapter, Settings};

const SSN: &str = "536-22-8814";
const EMAIL: &str = "ada.okafor@example.org";
const TOKEN: &str = "test-token";
const POLICY: &str = "[keys]\nredact = ['patient']\n";
const AUTHORIZED: (&str, &str) = ("Authorization", "Bearer test-token");
const JSON: (&str, &str) = ("Content-Type", "application/json");

fn start(port: u16, mode: Mode, token: Option<&str>, key: Option<&str>) -> Serving {
    let settings = Settings {
        listen: format!("127.0.0.1:{port}"),
        token: token.map(str::to_string),
        stand_in_key: key.map(|hex| StandInKey::from_hex(hex).unwrap()),
        threads: 2,
        max_body: 4096,
    };
    serve(JsonAdapter::open(settings, None), service(&format!("json-{port}"), POLICY, mode), port)
}

fn scan(serving: &Serving, options: &str, content_type: &str, body: &str) -> (u16, String) {
    serving.send("POST", &format!("/v1/scan{options}"), &[AUTHORIZED, ("Content-Type", content_type), ("X-App", "intake")], body.as_bytes())
}

#[test]
fn answers_with_the_redacted_document_and_findings_that_hold_no_value() {
    let api = start(19401, Mode::Redact, Some(TOKEN), None);
    let (status, answer) = scan(&api, "", "application/json", &format!(r#"{{"n": 1.0, "note": "mail {EMAIL}"}}"#));
    assert_eq!(status, 200, "{answer}");
    let expected = r#"{"redacted":true,"document":{"n":1.0,"note":"mail <EMAIL_ADDRESS>"},"findings":[{"path":"$.note","in":"value","entity":"EMAIL_ADDRESS","detector":"EmailRecognizer","score":1.00,"start":5,"end":27}]}"#;
    assert_eq!(answer, expected);
    assert!(api.telemetry.is_only_findings() && !api.telemetry.holds(EMAIL) && api.telemetry.holds("intake"));
    let metrics = api.metrics();
    assert!(metrics.contains("signal=\"json\"") && metrics.contains("qedact_json_requests_total"), "{metrics}");

    let (_, lines) = scan(&api, "", "application/x-ndjson", &format!("[\"{SSN}\"]\r\n\n{{\"ok\":true}}\n"));
    let documents: Vec<Value> = lines.lines().map(|line| json::parse(line).unwrap().get("document").unwrap().clone()).collect();
    assert_eq!(documents.iter().map(json::to_string).collect::<Vec<_>>(), vec!["[\"<US_SSN>\"]", "{\"ok\":true}"]);

    let (_, text) = scan(&api, "?return=findings", "text/plain", &format!("SSN {SSN}"));
    assert_eq!(text.matches("US_SSN").count(), 1);
    assert!(!text.contains("document") && text.contains("\"path\":\"$\"") && text.contains("\"start\":4"));

    api.service.lifecycle.start_draining();
    assert_eq!(scan(&api, "", "application/json", "1").0, 503);
}

#[test]
fn refuses_what_it_cannot_read_without_repeating_it() {
    let api = start(19402, Mode::Redact, Some(TOKEN), None);
    let refused = |options: &str, content_type: &str, body: &str, status: u16| {
        let (answered, answer) = scan(&api, options, content_type, body);
        assert_eq!(answered, status, "{answer}");
        assert!(!answer.contains(SSN) && answer.starts_with("{\"error\":"), "{answer}");
    };
    refused("", "application/json", &format!("{{\"a\": {SSN}"), 400);
    refused("", "application/x-ndjson", &format!("{{}}\n{SSN}x"), 400);
    refused("", "application/xml", SSN, 415);
    refused("?replace=stand-ins", "application/json", "{}", 400);
    refused(&format!("?replace={SSN}"), "application/json", "{}", 400);
    assert_eq!(api.send("POST", "/v1/scan", &[JSON], b"{}").0, 401);
    assert_eq!(api.send("POST", "/v1/scan", &[JSON, ("Authorization", "Bearer wrong")], b"{}").0, 401);
    assert_eq!(api.send("GET", "/v1/scan", &[AUTHORIZED], b"").0, 405);
    assert_eq!(api.send("POST", "/v1/other", &[AUTHORIZED], b"").0, 404);
    assert_eq!(api.send("GET", "/readyz", &[], b"").0, 200);
    let bomb = gzip::compress(&[b' '; 5000], 9);
    assert_eq!(api.send("POST", "/v1/scan", &[AUTHORIZED, JSON, ("Content-Encoding", "gzip")], &bomb).0, 413);
}

#[test]
fn makes_stand_ins_when_asked_with_a_key() {
    let api = start(19403, Mode::Redact, None, Some("000102030405060708090a0b0c0d0e0f"));
    let (_, answer) = scan(&api, "?replace=stand-ins", "application/x-ndjson", &format!("[\"{EMAIL}\"]\n[\"{EMAIL}\"]"));
    let stand_ins: Vec<&str> = answer.lines().map(|line| &line[line.find("[\"[").unwrap()..line.find("]\"]").unwrap()]).collect();
    assert!(stand_ins[0].starts_with("[\"[EMAIL_ADDRESS_") && stand_ins[0] == stand_ins[1], "{answer}");
}

#[test]
fn flag_mode_gives_the_document_back_and_says_so() {
    let api = start(19404, Mode::Flag, None, None);
    let (_, answer) = scan(&api, "", "application/json", &format!("{{\"patient\":\"{EMAIL}\"}}"));
    assert!(answer.starts_with(&format!("{{\"redacted\":false,\"document\":{{\"patient\":\"{EMAIL}\"}}")) && answer.contains("EMAIL_ADDRESS"), "{answer}");
    assert!(api.telemetry.holds("flagged") && !api.telemetry.holds(EMAIL));
}
