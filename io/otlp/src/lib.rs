//! OTLP's export requests (opentelemetry-proto v1), read straight from protobuf's wire format.
//!
//! [`rewrite`] reads a request by the schema in [`schema`], hands every string it holds to a
//! [`Visitor`], and writes the request back in a canonical form: known fields only, in schema
//! order, with one value for each singular field. That form is what any conforming decoder reads
//! from the input, since protobuf keeps the last of a repeated scalar and merges repeated
//! messages. So the backend sees only what the visitor saw, and a field that the schema doesn't
//! know, which no backend would show, can't carry text past it.
//!
//! [`json::decode`] turns OTLP/JSON into that protobuf, and [`response`] writes the protobuf
//! answer to an export.

mod encode;
pub mod json;
mod response;
mod schema;
mod walk;

pub use encode::Message;
pub use response::response;
pub use schema::Signal;
pub use walk::{rewrite, Ctx, Error, KeyRule, Visitor, MAX_NESTING};

#[cfg(test)]
mod tests {
    use super::*;

    /// Records each text and key, upper-cases texts, and redacts keys named `ssn`.
    struct Upper {
        seen: Vec<String>,
    }

    impl Visitor for Upper {
        fn rule(&self, key: &str) -> KeyRule {
            match key {
                "ssn" => KeyRule::Redact,
                "service.name" => KeyRule::Skip,
                _ => KeyRule::Scan,
            }
        }
        fn text(&mut self, ctx: &Ctx, field: &str, text: &str) -> Option<String> {
            self.seen.push(format!("{}|{}|{}|{}", ctx.service, ctx.trace_id, field, text));
            Some(text.to_uppercase())
        }
        fn key(&mut self, _: &Ctx, field: &str, key: &str) -> Option<String> {
            self.seen.push(format!("key {field} {key}"));
            None
        }
        fn redact(&mut self, _: &Ctx, _: &str) -> Option<String> {
            Some("<REDACTED>".to_string())
        }
    }

    fn resource(service: &str) -> Message {
        let mut r = Message::new();
        r.string_attribute(1, "service.name", service);
        r
    }

    fn logs(record: &Message, service: &str) -> Vec<u8> {
        let mut scope_logs = Message::new();
        scope_logs.message(2, record);
        let mut rl = Message::new();
        rl.message(2, &scope_logs).message(1, &resource(service));
        let mut req = Message::new();
        req.message(1, &rl);
        req.into_bytes()
    }

    fn walk(signal: Signal, bytes: &[u8]) -> (Vec<u8>, Vec<String>) {
        let mut v = Upper { seen: Vec::new() };
        let out = rewrite(signal, bytes, &mut v).unwrap();
        (out, v.seen)
    }

    #[test]
    fn visits_a_log_and_its_context() {
        let mut body = Message::new();
        body.string(1, "hello jane");
        let mut record = Message::new();
        record.message(5, &body).bytes(9, &[0xab, 0x01]).string_attribute(6, "ssn", "123-45-6789").string_attribute(6, "note", "x");
        let (out, seen) = walk(Signal::Logs, &logs(&record, "api"));
        assert!(seen.contains(&"api|ab01|log.body|hello jane".to_string()));
        assert!(seen.contains(&"api|ab01|log.attributes[note]|x".to_string()));
        assert!(seen.contains(&"key log.attributes.key ssn".to_string()));
        // The resource is visited, though written after the scope logs, and service.name is skipped.
        assert!(seen.contains(&"key resource.attributes.key service.name".to_string()));
        assert!(!seen.iter().any(|s| s.contains("resource.attributes[service.name]")));
        let again = walk(Signal::Logs, &out).1;
        assert!(again.contains(&"api|ab01|log.body|HELLO JANE".to_string()));
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(text.contains("<REDACTED>") && !text.contains("123-45-6789"));
    }

    /// Records where each text says it came from.
    struct Where {
        seen: Vec<String>,
    }

    impl Visitor for Where {
        fn rule(&self, _: &str) -> KeyRule {
            KeyRule::Scan
        }
        fn text(&mut self, ctx: &Ctx, field: &str, _: &str) -> Option<String> {
            self.seen.push(format!("{field} @ {}", ctx.code));
            None
        }
        fn key(&mut self, _: &Ctx, _: &str, _: &str) -> Option<String> {
            None
        }
        fn redact(&mut self, _: &Ctx, _: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn reads_where_in_the_code_a_record_came_from() {
        let mut body = Message::new();
        body.string(1, "x");
        let mut record = Message::new();
        record
            .message(5, &body)
            .string_attribute(6, "code.file.path", "billing/claims.py")
            .int_attribute(6, "code.line.number", 214)
            .string_attribute(6, "code.function.name", "submit_claim");
        let mut old = Message::new();
        old.message(5, &body).string_attribute(6, "code.function", "send").string_attribute(6, "code.namespace", "com.clinic.Mailer");
        let mut plain = Message::new();
        plain.message(5, &body);
        let mut scope_logs = Message::new();
        scope_logs.message(2, &record).message(2, &old).message(2, &plain);
        let mut rl = Message::new();
        rl.message(1, &resource("api")).message(2, &scope_logs);
        let mut req = Message::new();
        req.message(1, &rl);
        let mut v = Where { seen: Vec::new() };
        rewrite(Signal::Logs, &req.into_bytes(), &mut v).unwrap();
        assert!(v.seen.contains(&"log.body @ billing/claims.py:214 (submit_claim)".to_string()), "{:?}", v.seen);
        assert!(v.seen.contains(&"log.body @ com.clinic.Mailer.send".to_string()), "{:?}", v.seen);
        assert!(v.seen.contains(&"log.body @ ".to_string()), "{:?}", v.seen);
        assert!(v.seen.contains(&"resource.attributes[service.name] @ ".to_string()), "{:?}", v.seen);
    }

    #[test]
    fn drops_unknown_fields_and_keeps_the_last_scalar() {
        let mut record = Message::new();
        record.string(4242, "hidden jane doe").string(12, "first").string(12, "second");
        let (out, seen) = walk(Signal::Logs, &logs(&record, "api"));
        assert!(!seen.iter().any(|s| s.contains("hidden")));
        assert!(!seen.iter().any(|s| s.contains("first")));
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(!text.contains("hidden") && !text.contains("first") && text.contains("SECOND"));
    }

    #[test]
    fn merges_repeated_singular_messages() {
        // A body sent twice merges, and the string of the second wins.
        let mut a = Message::new();
        a.string(1, "one");
        let mut b = Message::new();
        b.string(1, "two");
        let mut record = Message::new();
        record.message(5, &a).message(5, &b);
        let (out, seen) = walk(Signal::Logs, &logs(&record, "api"));
        assert!(seen.contains(&"api||log.body|two".to_string()));
        assert!(!String::from_utf8_lossy(&out).contains("one"));
    }

    #[test]
    fn a_duplicate_key_takes_the_last() {
        // `key` sent twice: decoders use the last, so the rule must too.
        let mut any = Message::new();
        any.string(1, "123-45-6789");
        let mut kv = Message::new();
        kv.string(1, "note").string(1, "ssn").message(2, &any);
        let mut record = Message::new();
        record.message(6, &kv);
        let (out, _) = walk(Signal::Logs, &logs(&record, "api"));
        assert!(!String::from_utf8_lossy(&out).contains("6789"));
    }

    #[test]
    fn names_nested_values() {
        let mut leaf = Message::new();
        leaf.string(1, "deep");
        let mut kv = Message::new();
        kv.string(1, "address").message(2, &leaf);
        let mut list = Message::new();
        list.message(1, &kv);
        let mut map = Message::new();
        map.message(6, &list);
        let mut array = Message::new();
        array.message(1, &map);
        let mut outer = Message::new();
        outer.message(5, &array);
        let mut record = Message::new();
        record.message(5, &outer);
        let (_, seen) = walk(Signal::Logs, &logs(&record, "api"));
        assert!(seen.contains(&"api||log.body[][address]|deep".to_string()), "{seen:?}");
    }

    #[test]
    fn refuses_bad_input() {
        let mut v = Upper { seen: Vec::new() };
        assert_eq!(rewrite(Signal::Logs, &[0x0a, 0x05, 0x01], &mut v), Err(Error::Malformed("bad wire format")));
        // resource_logs as a varint.
        assert_eq!(rewrite(Signal::Logs, &[0x08, 0x01], &mut v), Err(Error::Malformed("field of the wrong wire type")));
        let mut record = Message::new();
        record.bytes(12, &[0xff, 0xfe]);
        assert_eq!(rewrite(Signal::Logs, &logs(&record, "api"), &mut v), Err(Error::Malformed("string is not UTF-8")));
        let mut value = Message::new();
        value.string(1, "x");
        for _ in 0..MAX_NESTING + 1 {
            let mut array = Message::new();
            array.message(1, &value);
            let mut wrapped = Message::new();
            wrapped.message(5, &array);
            value = wrapped;
        }
        let mut record = Message::new();
        record.message(5, &value);
        assert_eq!(rewrite(Signal::Logs, &logs(&record, "api"), &mut v), Err(Error::TooDeep));
        assert_eq!(rewrite(Signal::Traces, &[], &mut v), Ok(Vec::new()));
    }

    #[test]
    fn walks_spans_and_metrics() {
        let mut status = Message::new();
        status.string(2, "failed for jane");
        let mut event = Message::new();
        event.string(2, "exception").string_attribute(3, "exception.message", "no jane");
        let mut span = Message::new();
        span.bytes(1, &[1, 2]).bytes(2, &[3]).string(5, "GET /jane").fixed64(7, 5).message(11, &event).message(15, &status);
        let mut ss = Message::new();
        ss.message(2, &span);
        let mut rs = Message::new();
        rs.message(1, &resource("web")).message(2, &ss);
        let mut req = Message::new();
        req.message(1, &rs);
        let (out, seen) = walk(Signal::Traces, &req.into_bytes());
        assert!(seen.contains(&"web|0102|span.name|GET /jane".to_string()));
        assert!(seen.contains(&"web|0102|span.events.name|exception".to_string()));
        assert!(seen.contains(&"web|0102|span.events.attributes[exception.message]|no jane".to_string()));
        assert!(seen.contains(&"web|0102|span.status.message|failed for jane".to_string()));
        assert!(String::from_utf8_lossy(&out).contains("GET /JANE"));

        let mut point = Message::new();
        point.string_attribute(7, "user", "jane").fixed64(3, 9).double(4, 1.5);
        let mut gauge = Message::new();
        gauge.message(1, &point);
        let mut metric = Message::new();
        metric.string(1, "requests").string(3, "1").message(5, &gauge);
        let mut sm = Message::new();
        sm.message(2, &metric);
        let mut rm = Message::new();
        rm.message(1, &resource("web")).message(2, &sm);
        let mut req = Message::new();
        req.message(1, &rm);
        let (_, seen) = walk(Signal::Metrics, &req.into_bytes());
        assert!(seen.contains(&"web||metric.name|requests".to_string()));
        assert!(seen.contains(&"web||metric.attributes[user]|jane".to_string()));
    }
}
