mod proxy;

use engine::{Detector, Policy};
use findings::prompt_rules::PromptRules;
use findings::Mode;
use prompt_format::Format;
use prompt_redaction::request::{redact_request, Caller, Inspection, PromptRedaction, RequestError};
use prompt_redaction::response::SseRestorer;
use prompt_redaction::stand_ins::StandInKey;

pub use proxy::{Proxy, APP};

pub const SSN: &str = "536-22-8814";
pub const EMAIL: &str = "ada.okafor@example.org";

pub fn stand_in_key() -> StandInKey {
    StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap()
}

pub fn redact_with(format: &Format, body: &str, rules: &PromptRules, mode: Mode) -> Result<PromptRedaction, RequestError> {
    redact_under("[keys]\nredact = ['patient']\n", format, body, rules, mode)
}

pub fn redact_under(policy: &str, format: &Format, body: &str, rules: &PromptRules, mode: Mode) -> Result<PromptRedaction, RequestError> {
    let detector = Detector::patterns_only(100);
    let policy = Policy::parse(policy).unwrap();
    let key = stand_in_key();
    let caller = Caller { app: APP, instance: "qedact-0" };
    let inspection = Inspection { format: &format.request, policy: &policy, detector: &detector, rules, mode, key: &key, caller };
    redact_request(body.as_bytes(), &inspection)
}

pub fn redact(format: &Format, body: &str) -> PromptRedaction {
    redact_with(format, body, &PromptRules::default(), Mode::Redact).unwrap()
}

pub fn assert_hides_ssn(format: &Format, body_with_ssn: &str) {
    let forwarded = String::from_utf8(redact(format, &body_with_ssn.replace("SSN", SSN)).body).unwrap();
    assert!(forwarded.contains("US_SSN_") && !forwarded.contains(SSN), "{body_with_ssn}: {forwarded}");
    assert!(json::parse(&forwarded).is_ok(), "{body_with_ssn}: {forwarded}");
}

pub fn stand_in_of(redaction: &PromptRedaction, entity: &str) -> String {
    let forwarded = String::from_utf8_lossy(&redaction.body).into_owned();
    let start = forwarded.find(&format!("[{entity}_")).unwrap();
    let end = start + forwarded[start..].find(']').unwrap() + 1;
    forwarded[start..end].to_string()
}

pub fn restored_stream(format: &Format, redaction: &PromptRedaction, upstream: &str, bytes_at_once: usize) -> String {
    let mut restorer = SseRestorer::new(&format.reply, &redaction.restoration);
    let mut output = Vec::new();
    for bytes in upstream.as_bytes().chunks(bytes_at_once) {
        output.extend(restorer.push(bytes));
    }
    output.extend(restorer.finish());
    String::from_utf8(output).unwrap()
}

pub fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}
