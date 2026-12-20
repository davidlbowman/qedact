//! JSON inside a string, as when an app logs an object: `loaded patient {"name": ...}`.
//!
//! Scanned as one text, a JSON dump confuses the NER models: detections run across the
//! punctuation and swallow the whole object. So JSON is taken apart. Each string in it is scanned
//! on its own, keys get the same rules as attribute keys, and the JSON is written back, still
//! valid, only if something in it was redacted.

use serde_json::Value;

/// The text before the JSON, and the JSON, when the text from its first `{` or `[` on is JSON.
pub fn split(text: &str) -> Option<(&str, Value)> {
    let start = text.find(['{', '['])?;
    let value: Value = serde_json::from_str(&text[start..]).ok()?;
    Some((&text[..start], value))
}

/// Calls `f` with each string in `value`, except those under keys `redacts` says are redacted
/// whole.
pub fn strings(value: &Value, redacts: &dyn Fn(&str) -> bool, f: &mut dyn FnMut(&str)) {
    match value {
        Value::String(s) => f(s),
        Value::Array(items) => {
            for item in items {
                strings(item, redacts, f);
            }
        }
        Value::Object(fields) => {
            for (key, v) in fields {
                if !redacts(key) {
                    strings(v, redacts, f);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_json_after_a_message() {
        let (prefix, value) = split(r#"loaded patient {"name":"Ada","n":[1,"x"]}"#).unwrap();
        assert_eq!(prefix, "loaded patient ");
        let mut seen = Vec::new();
        strings(&value, &|k| k == "n", &mut |s| seen.push(s.to_owned()));
        assert_eq!(seen, ["Ada"]);
    }

    #[test]
    fn text_that_isnt_json_is_left_alone() {
        assert!(split("GET /patients/{id}/labs").is_none());
        assert!(split("a { b").is_none());
        assert!(split("plain text").is_none());
    }

    #[test]
    fn key_order_is_kept() {
        let (_, value) = split(r#"{"z":1,"a":2}"#).unwrap();
        assert_eq!(serde_json::to_string(&value).unwrap(), r#"{"z":1,"a":2}"#);
    }
}
