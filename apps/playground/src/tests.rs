use http::{Headers, Request, Response};
use json::Value;

use crate::inspection::Inspector;
use crate::page::{content_security_policy, PAGE};
use crate::server::{Playground, LARGEST_TEXT};

const POLICY: &str = "[keys]\nredact = ['ssn']\n[detect]\nscore_threshold = 0.4\n[detect.keyed_values]\nPERSON = ['patient']\n[[detect.models]]\nname = 'absent'\npath = 'absent'\nlabels = { PER = 'PERSON' }\n";
const HOSTILE: &str = "<script>alert(1)</script> <img src=x onerror=alert(1)> mail ada@example.org </textarea>";

fn playground() -> Playground {
    Playground::new(Inspector::load(POLICY, "/nowhere").unwrap())
}

fn send(playground: &Playground, method: &str, target: &str, headers: &[(&str, &str)], body: &str) -> Response {
    let mut sent = Headers::new();
    for (name, value) in headers {
        sent.add(name, value);
    }
    playground.answer(&Request { method: method.to_string(), target: target.to_string(), headers: sent, body: body.as_bytes().to_vec() })
}

fn inspect(playground: &Playground, text: &str, mode: &str) -> Value {
    let mut body = "{\"text\":".to_string();
    json::write_string(&mut body, text);
    body.push_str(&format!(",\"mode\":\"{mode}\"}}"));
    let response = send(playground, "POST", "/inspect", &[("Host", "localhost:14880"), ("Content-Type", "application/json")], &body);
    assert_eq!(response.status, 200, "{}", String::from_utf8_lossy(&response.body));
    json::parse(&String::from_utf8(response.body).unwrap()).unwrap()
}

fn joined(result: &Value, prefer: &str) -> String {
    let segments = result.get("segments").and_then(Value::as_array).unwrap();
    segments.iter().map(|segment| segment.get(prefer).or_else(|| segment.get("text")).and_then(Value::as_str).unwrap()).collect()
}

fn redacted(result: &Value) -> &str {
    result.get("redacted").and_then(Value::as_str).unwrap()
}

#[test]
fn segments_rebuild_the_text_and_its_redaction_in_every_mode() {
    let playground = playground();
    for text in [HOSTILE, "", "héllo ada@example.org 王伟", "saved {\"ssn\":536228814,\"note\":\"mail ada@example.org\"}", "[\"ada@example.org\"]"] {
        for mode in ["telemetry", "prompt", "strict"] {
            let result = inspect(&playground, text, mode);
            assert_eq!(joined(&result, "text"), text, "{mode}");
            assert_eq!(joined(&result, "replacement"), redacted(&result), "{mode}");
            assert!(!redacted(&result).contains("ada@example.org"), "{mode} {result:?}");
        }
    }
}

#[test]
fn each_mode_replaces_in_its_own_way() {
    let playground = playground();
    let text = "mail ada@example.org about Okafor, then ada@example.org";
    assert_eq!(redacted(&inspect(&playground, text, "telemetry")), "mail <EMAIL_ADDRESS> about Okafor, then <EMAIL_ADDRESS>");
    let prompt = inspect(&playground, text, "prompt");
    let tags: Vec<&str> = redacted(&prompt).split('[').skip(1).filter_map(|rest| rest.split(']').next()).collect();
    assert_eq!(tags.len(), 2, "{prompt:?}");
    assert!(tags[0] == tags[1] && tags[0].starts_with("EMAIL_ADDRESS"), "{tags:?}");
    assert!(!redacted(&inspect(&playground, text, "strict")).contains("Okafor"));
    assert_eq!(redacted(&inspect(&playground, text, "telemetry")), "mail <EMAIL_ADDRESS> about Okafor, then <EMAIL_ADDRESS>");
}

#[test]
fn values_under_a_redacted_key_go_whole_and_the_json_stays_valid() {
    let result = inspect(&playground(), "saved {\"ssn\":536228814}", "telemetry");
    assert_eq!(redacted(&result), "saved {\"ssn\":\"<REDACTED>\"}");
}

#[test]
fn pasted_markup_is_only_ever_returned_as_json_text() {
    let playground = playground();
    let mut body = "{\"mode\":\"telemetry\",\"text\":".to_string();
    json::write_string(&mut body, HOSTILE);
    body.push('}');
    let response = send(&playground, "POST", "/inspect", &[("Host", "127.0.0.1:14880"), ("Content-Type", "application/json")], &body);
    assert_eq!(response.headers.get("Content-Type"), Some("application/json"));
    assert_eq!(response.headers.get("X-Content-Type-Options"), Some("nosniff"));
    assert!(joined(&json::parse(&String::from_utf8(response.body).unwrap()).unwrap(), "text").contains("<script>alert(1)</script>"));
}

#[test]
fn the_page_has_no_way_to_turn_text_into_markup_or_reach_outside() {
    for forbidden in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function", "createContextualFragment", "DOMParser", "srcdoc", "http://", "https://", "localStorage", "sessionStorage", " style=\"", " onclick="] {
        assert!(!PAGE.contains(forbidden), "{forbidden}");
    }
    assert_eq!((PAGE.matches("<script").count(), PAGE.matches("<style").count()), (1, 1));
}

#[test]
fn the_content_security_policy_allows_only_the_pages_own_script_and_style() {
    let policy = content_security_policy("<style></style><script>alert(1)</script>");
    assert!(policy.starts_with("default-src 'none'; "));
    assert!(policy.contains("style-src 'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='"), "{policy}");
    assert!(!policy.contains("unsafe"));
    let page = send(&playground(), "GET", "/", &[("Host", "localhost")], "");
    assert_eq!(page.headers.get("Content-Security-Policy"), Some(content_security_policy(PAGE).as_str()));
    assert_eq!(page.headers.get("Cache-Control"), Some("no-store"));
}

#[test]
fn refuses_other_sites_and_malformed_requests() {
    let playground = playground();
    let json = ("Content-Type", "application/json");
    let good = "{\"text\":\"x\",\"mode\":\"telemetry\"}";
    let status = |headers: &[(&str, &str)], body: &str| send(&playground, "POST", "/inspect", headers, body).status;
    assert_eq!(status(&[("Host", "[::1]:14880"), json], good), 200);
    for host in ["evil.example", "localhost.evil.example", "127.0.0.1.evil.example:14880", "localhost:x"] {
        assert_eq!(status(&[("Host", host), json], good), 403, "{host}");
    }
    assert_eq!(status(&[json], good), 403);
    assert_eq!(status(&[("Host", "localhost"), ("Content-Type", "text/plain")], good), 415);
    for broken in ["", "{", "{\"mode\":\"telemetry\"}", "{\"text\":\"x\",\"mode\":\"loose\"}"] {
        assert_eq!(status(&[("Host", "localhost"), json], broken), 400, "{broken}");
    }
    let long = format!("{{\"text\":\"{}\",\"mode\":\"telemetry\"}}", "x".repeat(LARGEST_TEXT + 1));
    assert_eq!(status(&[("Host", "localhost"), json], &long), 413);
}

#[test]
fn says_when_only_patterns_are_loaded() {
    let response = send(&playground(), "GET", "/coverage", &[("Host", "localhost")], "");
    let coverage = json::parse(&String::from_utf8(response.body).unwrap()).unwrap();
    assert_eq!(coverage.get("level").and_then(Value::as_str), Some("patterns"));
    assert_eq!(coverage.get("command").and_then(Value::as_str), Some("make models train"));
}
