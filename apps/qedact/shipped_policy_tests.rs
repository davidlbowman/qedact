use std::collections::BTreeMap;

use engine::{Detector, Hit, Policy};
use findings::{FindingKey, Findings, Mode};
use otlp::build::{logs_request, Attributes, LogRecord, Resource, Scope};
use otlp::Signal;
use otlp_redaction::{collect_texts, Redactor};

const SHIPPED_POLICY: &str = include_str!("qedact.toml");

fn shipped_policy() -> Policy {
    Policy::parse(SHIPPED_POLICY).unwrap()
}

#[test]
fn the_shipped_policy_parses_and_matches_keys() {
    let policy = shipped_policy();
    for key in [
        "patient.mrn",
        "patient",
        "enduser.id",
        "client.address",
        "user.email",
        "http.request.header.authorization",
        "http.request.header.x-patient-id",
        "insurance.member_id",
        "dob",
        "user.home_address",
        "address",
        "Patient_Name",
    ] {
        assert!(policy.redacts_key(key), "{key} should be redacted");
    }
    for key in [
        "service.name",
        "http.route",
        "url.path",
        "db.query.text",
        "exception.message",
        "http.request.method",
        "db.system.name",
        "server.address",
        "gen_ai.usage.input_tokens",
    ] {
        assert!(!policy.redacts_key(key), "{key} should be scanned, not redacted");
    }
    assert!(policy.skips_key("service.name"));
    assert!(!policy.skips_key("http.request.method"));
    assert!(!policy.accepts("URL", 0.5));
    assert!(policy.accepts("URL", 0.6));
    assert!(policy.accepts("PERSON", 0.5));
    assert!(!policy.accepts("ORGANIZATION", 1.0));
    assert!(policy.accepts_in_key("EMAIL_ADDRESS"));
    assert!(!policy.accepts_in_key("PERSON"));
    assert_eq!(policy.models.len(), 1);
}

#[test]
fn patterns_alone_find_shapes_and_cache_them() {
    let policy = shipped_policy();
    let detector = Detector::patterns_only(10);
    let texts = vec!["ssn 536-22-8814 and jane@example.org".to_string(), "ok".to_string()];
    let (hits, stats) = detector.analyze(&texts, &policy);
    let entities: Vec<&str> = hits[0].iter().map(|hit| hit.entity.as_str()).collect();
    assert!(entities.contains(&"US_SSN") && entities.contains(&"EMAIL_ADDRESS"), "{entities:?}");
    assert!(hits[1].is_empty());
    assert_eq!(stats.analyzed, 1);
    let (_, stats) = detector.analyze(&texts, &policy);
    assert_eq!(stats.cached, 1);
}

fn person(start: usize, end: usize) -> Hit {
    Hit { start, end, entity: "PERSON".to_string(), score: 0.9, detector: "test".to_string() }
}

fn log_request(record: LogRecord, resource: &Resource) -> Vec<u8> {
    logs_request(resource, &Scope::unnamed(), &[record])
}

fn log_request_with_mrn_attribute(body: &str) -> Vec<u8> {
    let mut record = LogRecord::new(0);
    record.body(body).string_attribute("patient.mrn", "48213977");
    let mut resource = Resource::new();
    resource.string_attribute("service.name", "api");
    log_request(record, &resource)
}

fn redact_with_hits(request: &[u8], hits_for: &dyn Fn(&str) -> Vec<Hit>, mode: Mode) -> (String, Findings) {
    let policy = shipped_policy();
    let texts = collect_texts(&policy, Signal::Logs, request).unwrap();
    let hits: Vec<Vec<Hit>> = texts.iter().map(|text| hits_for(text)).collect();
    let mut redactor = Redactor::new(&policy, texts, hits, mode);
    let redacted = otlp::rewrite(Signal::Logs, request, &mut redactor).unwrap();
    (String::from_utf8_lossy(&redacted).to_string(), redactor.into_findings())
}

#[test]
fn json_in_a_log_line_is_redacted_value_by_value() {
    let body = r#"loaded patient {"name":"Ada Okafor","ssn":"123-45-6789","lab":"CMP"}"#;
    let request = log_request_with_mrn_attribute(body);
    let (redacted, findings) = redact_with_hits(&request, &|text| if text == "Ada Okafor" { vec![person(0, 10)] } else { vec![] }, Mode::Redact);
    assert!(redacted.contains(r#"loaded patient {"name":"<PERSON>","ssn":"<REDACTED>","lab":"CMP"}"#), "{redacted}");
    assert!(!redacted.contains("48213977"));
    let fields: Vec<&str> = findings.keys().map(|key| key.field.as_str()).collect();
    assert!(fields.contains(&"log.body.json[name]"));
    assert!(fields.contains(&"log.body.json[ssn]"));
    assert!(fields.contains(&"log.attributes[patient.mrn]"));
    assert!(findings.keys().all(|key| key.service == "api"));
}

#[test]
fn findings_say_where_in_the_code_with_names_redacted_even_in_flag_mode() {
    let mut record = LogRecord::new(0);
    record
        .body("results for Ada Okafor")
        .string_attribute("code.file.path", "/home/aokafor/app/labs.py")
        .int_attribute("code.line.number", 88);
    let request = log_request(record, &Resource::new());
    let location = "/home/aokafor/app/labs.py:88";
    let texts = collect_texts(&shipped_policy(), Signal::Logs, &request).unwrap();
    assert!(texts.iter().any(|text| text == location), "{texts:?}");
    let hits_for = |text: &str| match text {
        "results for Ada Okafor" => vec![person(12, 22)],
        text if text == location => vec![person(6, 13)],
        _ => vec![],
    };
    let (_, findings) = redact_with_hits(&request, &hits_for, Mode::Flag);
    let locations: Vec<&str> = findings.keys().map(|key: &FindingKey| key.redacted_code_location.as_str()).collect();
    assert!(locations.contains(&"/home/<PERSON>/app/labs.py:88"), "{locations:?}");
    assert!(!locations.iter().any(|location| location.contains("aokafor")));
}

#[test]
fn flag_mode_records_and_changes_nothing() {
    let body = "results for Ada Okafor";
    let request = log_request_with_mrn_attribute(body);
    let (forwarded, findings) = redact_with_hits(&request, &|text| if text == body { vec![person(12, 22)] } else { vec![] }, Mode::Flag);
    assert!(forwarded.contains(body) && forwarded.contains("48213977"));
    assert_eq!(findings.len(), 2);
}

fn guessed_name(text: &str, name: &str) -> Vec<Hit> {
    let guess = |start: usize| Hit { start, end: start + name.len(), entity: "PERSON".to_string(), score: 0.9, detector: "multilingual-bert-ner-compact".to_string() };
    text.find(name).map(guess).into_iter().collect()
}

#[test]
fn names_of_code_stay_whole_in_their_attribute_and_in_the_source_location_of_findings() {
    let mut record = LogRecord::new(0);
    record
        .body("no coverage for eligibility")
        .string_attribute("code.file.path", "clinic/billing/eligibility.py")
        .int_attribute("code.line.number", 203)
        .string_attribute("code.function.name", "check_eligibility");
    let request = log_request(record, &Resource::new());
    let (redacted, findings) = redact_with_hits(&request, &|text| guessed_name(text, "eligibility"), Mode::Redact);
    assert!(redacted.contains("check_eligibility") && redacted.contains("clinic/billing/eligibility.py"), "{redacted}");
    assert!(redacted.contains("no coverage for <PERSON>"), "{redacted}");
    let locations: Vec<&str> = findings.keys().map(|key| key.redacted_code_location.as_str()).collect();
    assert_eq!(locations, vec!["clinic/billing/eligibility.py:203 (check_eligibility)"]);
}

#[test]
fn people_and_identifiers_written_where_names_of_code_go_are_still_redacted() {
    let mut record = LogRecord::new(0);
    record.string_attribute("code.file.path", "/home/aokafor/labs.py").string_attribute("code.function.name", "Ada Okafor").string_attribute("db.namespace", "ada.okafor@example.org");
    let request = log_request(record, &Resource::new());
    let policy = shipped_policy();
    let detector = Detector::patterns_only(0);
    let hits_for = |text: &str| {
        let mut hits = detector.analyze(&[text.to_string()], &policy).0.remove(0);
        hits.extend(guessed_name(text, "Ada Okafor"));
        hits
    };
    let (redacted, _) = redact_with_hits(&request, &hits_for, Mode::Redact);
    assert!(!redacted.contains("kafor"), "{redacted}");
}

#[test]
fn a_random_uuid_is_left_alone_unless_its_key_says_whose_it_is() {
    let policy = shipped_policy();
    let detector = Detector::patterns_only(0);
    let uuid = "0d8f4796-8ed6-46c0-a928-e8cd2ca960ae";
    let entities = |text: String| detector.analyze(&[text], &policy).0.remove(0).into_iter().map(|hit| hit.entity).collect::<Vec<_>>();
    assert!(entities(format!("request {uuid} done")).is_empty());
    assert_eq!(entities(format!("patient_id={uuid} loaded")), vec!["MEDICAL_RECORD_NUMBER".to_string()]);
    assert!(policy.redacts_key("patient.id"));
}

#[test]
fn finding_summaries_name_the_entity_field_service_and_code() {
    let key = FindingKey {
        signal: "logs",
        service: "clinic-api".to_string(),
        instance: "pod-1".to_string(),
        field: "log.body".to_string(),
        redacted_code_location: "labs.py:42".to_string(),
        entity: "PERSON".to_string(),
        detector: "test".to_string(),
        action: findings::Action::Redacted,
    };
    let finding = findings::Finding { count: 2, highest_score: 0.9, first_trace_id: String::new(), first_span_id: String::new() };
    assert_eq!(findings::export::summary(&key, &finding), "redacted 2 PERSON in log.body of clinic-api, logged at labs.py:42");
    let mut findings = BTreeMap::new();
    findings.insert(key, finding);
    let unowned = findings::export::export_request(&findings, &|_| None, "qedact-0", 1);
    assert!(!contains(&unowned, b"qedact.owner.team"));
    let labs = findings::owners::Owner { team: "labs".to_string(), contact: "#labs-oncall".to_string() };
    let owned = findings::export::export_request(&findings, &|key| (key.service == "clinic-api").then(|| labs.clone()), "qedact-0", 1);
    assert!(contains(&owned, b"qedact.owner.team") && contains(&owned, b"labs") && contains(&owned, b"#labs-oncall"));
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}
