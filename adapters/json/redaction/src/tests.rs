use engine::{Detector, Policy};
use json::Value;
use prompt_redaction::stand_ins::StandInKey;

use crate::{inspect, Change, Inspected, Part, Unreadable, Replacement};

const POLICY: &str = "[keys]\nredact = ['patient', 'mrn', 'ssn']\n[detect.keys]\nentities = ['EMAIL_ADDRESS', 'US_SSN']\n[detect.keyed_values]\nMEDICAL_RECORD_NUMBER = ['chart_no']\nPERSON = ['user']\n";
const SSN: &str = "536-22-8814";
const EMAIL: &str = "ada.okafor@example.org";

fn inspected(document: &str) -> Inspected {
    let policy = Policy::parse(POLICY).unwrap();
    inspect(&policy, &Detector::patterns_only(100), "clinic", vec![json::parse(document).unwrap()]).unwrap()
}

fn labelled(document: &str) -> String {
    json::to_string(&inspected(document).redacted(Replacement::Labels, &|_, _| Change::Replace).remove(0))
}

fn paths(document: &str) -> Vec<(String, String, String)> {
    inspected(document).found.remove(0).into_iter().map(|found| (found.path, found.field, found.hit.entity)).collect()
}

#[test]
fn only_strings_change_and_everything_else_is_kept_as_it_was_written() {
    let document = format!(r#"{{"z":1.50,"a":-0,"big":12345678901234567890123,"e":1E+2,"ok":true,"none":null,"z":"dup","note":"mail {EMAIL} now","rows":[[],{{}},"plain"]}}"#);
    assert_eq!(labelled(&document), document.replace(EMAIL, "<EMAIL_ADDRESS>"));
}

#[test]
fn both_of_two_members_with_one_name_are_scanned() {
    let document = format!(r#"{{"note":"{EMAIL}","note":"id {SSN}"}}"#);
    assert_eq!(labelled(&document), r#"{"note":"<EMAIL_ADDRESS>","note":"id <US_SSN>"}"#);
}

#[test]
fn everything_under_a_sensitive_name_is_hidden_and_booleans_and_nulls_stay() {
    let document = format!(r#"{{"patient":{{"id":12,"tags":["x",""],"active":true,"gone":null,"mail":"{EMAIL}"}},"count":12}}"#);
    assert_eq!(labelled(&document), r#"{"patient":{"id":"<REDACTED>","tags":["<REDACTED>",""],"active":true,"gone":null,"mail":"<EMAIL_ADDRESS>"},"count":12}"#);
    assert_eq!(labelled(r#"{"mrn":"<REDACTED>"}"#), r#"{"mrn":"<REDACTED>"}"#);
}

#[test]
fn a_number_is_hidden_only_where_its_name_says_it_identifies_someone() {
    assert_eq!(labelled(r#"{"chart_no":48213977,"elapsed":2065550143,"user":12}"#), r#"{"chart_no":"<MEDICAL_RECORD_NUMBER>","elapsed":2065550143,"user":12}"#);
}

#[test]
fn a_value_is_read_with_its_name_and_only_the_value_is_reported() {
    let found = inspected(r#"{"rows":[{"chart_no":"A48-213977"}]}"#).found.remove(0).remove(0);
    assert_eq!((found.path.as_str(), found.field.as_str(), found.hit.start, found.hit.end), ("$.rows[0].chart_no", "rows[].chart_no", 0, 10));
    assert!(found.part == Part::Value && found.hit.entity == "MEDICAL_RECORD_NUMBER");
}

#[test]
fn json_inside_a_string_stays_json() {
    let inner = format!(r#"{{"patient": {{"n": 7}}, "note": "caf\u00e9 {EMAIL}"}}"#);
    let mut document = "{\"payload\":".to_string();
    json::write_string(&mut document, &inner);
    document.push('}');
    let rewritten = json::parse(&labelled(&document)).unwrap();
    let payload = rewritten.get("payload").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(payload, r#"{"patient": {"n": "<REDACTED>"}, "note": "caf\u00e9 <EMAIL_ADDRESS>"}"#);
}

#[test]
fn names_that_hold_identifiers_are_replaced_without_merging_members_or_showing_in_paths() {
    let document = format!(r#"{{"{EMAIL}":1,"bo@example.org":"{SSN}","<EMAIL_ADDRESS>":3,"{EMAIL}":4}}"#);
    assert_eq!(labelled(&document), r#"{"<EMAIL_ADDRESS>_2":1,"<EMAIL_ADDRESS>_3":"<US_SSN>","<EMAIL_ADDRESS>":3,"<EMAIL_ADDRESS>_2":4}"#);
    let found = paths(&document);
    assert_eq!(found[0], (r#"$["<EMAIL_ADDRESS>"]"#.to_string(), "*".to_string(), "US_SSN".to_string()));
    assert_eq!(found.len(), 4);
    assert!(found.iter().all(|(path, field, _)| !path.contains("example.org") && !field.contains("example.org")));
}

#[test]
fn findings_for_reports_leave_out_names_that_are_not_plain_words() {
    let document = format!(r#"{{"a b":{{"48213977":["{SSN}"]}}}}"#);
    assert_eq!(paths(&document), vec![(r#"$["a b"]["48213977"][0]"#.to_string(), "*.*[]".to_string(), "US_SSN".to_string())]);
}

#[test]
fn stand_ins_are_the_same_for_the_same_value_in_every_document() {
    let policy = Policy::parse(POLICY).unwrap();
    let documents = [format!(r#"["{EMAIL}"]"#), format!(r#"{{"to":"{EMAIL}"}}"#)].iter().map(|text| json::parse(text).unwrap()).collect();
    let inspected = inspect(&policy, &Detector::patterns_only(100), "clinic", documents).unwrap();
    let key = StandInKey::from_hex("000102030405060708090a0b0c0d0e0f").unwrap();
    let redacted: Vec<String> = inspected.redacted(Replacement::StandIns(&key), &|_, _| Change::Replace).iter().map(json::to_string).collect();
    let stand_in = redacted[0].trim_start_matches("[\"").trim_end_matches("\"]");
    assert!(stand_in.starts_with("[EMAIL_ADDRESS_") && redacted[1].contains(stand_in), "{redacted:?}");
}

#[test]
fn a_found_value_can_be_nulled_or_kept_in_place() {
    let inspected = inspected(&format!(r#"{{"mrn":48213977,"note":"{EMAIL}","n":3}}"#));
    let written = |change: Change| json::to_string(&inspected.redacted(Replacement::Labels, &|_, _| change)[0]);
    assert_eq!(written(Change::Null), r#"{"mrn":null,"note":null,"n":3}"#);
    assert_eq!(written(Change::Keep), format!(r#"{{"mrn":48213977,"note":"{EMAIL}","n":3}}"#));
}

#[test]
fn a_document_whose_paths_would_fill_the_memory_is_refused() {
    let policy = Policy::parse("").unwrap();
    let items = vec![Value::String("abc".to_string()); 300];
    let document = Value::Object(vec![("n".repeat(1 << 20), Value::Array(items))]);
    assert_eq!(inspect(&policy, &Detector::patterns_only(0), "clinic", vec![document]).err(), Some(Unreadable::PathsTooLong));
}

#[test]
fn a_document_that_is_one_scalar_is_read_too() {
    assert_eq!(labelled(&format!("\"{SSN}\"")), "\"<US_SSN>\"");
    assert_eq!(paths(&format!("\"{SSN}\"")), vec![("$".to_string(), "document".to_string(), "US_SSN".to_string())]);
    assert_eq!(labelled("17"), "17");
}

#[test]
fn a_name_is_judged_by_itself_and_not_by_the_names_before_it() {
    let detector = Detector::patterns_only(1000);
    let policy = Policy::parse(POLICY).unwrap();
    let with_name = |name: &str| json::parse(&format!("{{\"{name}\":true}}")).unwrap();
    for number in 0..30 {
        inspect(&policy, &detector, "app", vec![with_name(&format!("ada{number}@example.org"))]).unwrap();
    }
    assert!(inspect(&policy, &detector, "app", vec![with_name("visits_e20ccedd")]).unwrap().found[0].is_empty());
}
