mod bridge;
pub mod build;
mod context;
mod encode;
pub mod field;
pub mod json;
mod response;
mod schema;
mod walk;

pub use context::Context;
pub use encode::Message;
pub use response::encode_response;
pub use schema::Signal;
pub use walk::{rewrite, Error, KeyRule, Visitor, MAX_NESTING};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{key_value, Value};

    struct UppercasingRecorder {
        seen: Vec<String>,
    }

    impl Visitor for UppercasingRecorder {
        fn key_rule(&self, key: &str) -> KeyRule {
            match key {
                "ssn" => KeyRule::Redact,
                "service.name" => KeyRule::Skip,
                _ => KeyRule::Scan,
            }
        }
        fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
            self.seen.push(format!("{}|{}|{}|{}", context.service, context.trace_id, field, text));
            Some(text.to_uppercase())
        }
        fn visit_key(&mut self, _: &Context, field: &str, key: &str) -> Option<String> {
            self.seen.push(format!("key {field} {key}"));
            None
        }
        fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
            Some("<REDACTED>".to_string())
        }
    }

    fn resource(service: &str) -> Message {
        let mut resource = Message::new();
        resource.message(1, &key_value("service.name", &Value::string(service)));
        resource
    }

    fn logs_request(record: &Message, service: &str) -> Vec<u8> {
        let mut scope_logs = Message::new();
        scope_logs.message(2, record);
        let mut resource_logs = Message::new();
        resource_logs.message(2, &scope_logs).message(1, &resource(service));
        let mut request = Message::new();
        request.message(1, &resource_logs);
        request.into_bytes()
    }

    fn rewrite_and_record(signal: Signal, bytes: &[u8]) -> (Vec<u8>, Vec<String>) {
        let mut recorder = UppercasingRecorder { seen: Vec::new() };
        let rewritten = rewrite(signal, bytes, &mut recorder).unwrap();
        (rewritten, recorder.seen)
    }

    #[test]
    fn visits_a_log_and_its_context_even_when_the_resource_comes_last() {
        let mut body = Message::new();
        body.string(1, "hello jane");
        let mut record = Message::new();
        record.message(5, &body).bytes(9, &[0xab, 0x01]).message(6, &key_value("ssn", &Value::string("123-45-6789"))).message(6, &key_value("note", &Value::string("x")));
        let (rewritten, seen) = rewrite_and_record(Signal::Logs, &logs_request(&record, "api"));
        assert!(seen.contains(&"api|ab01|log.body|hello jane".to_string()));
        assert!(seen.contains(&"api|ab01|log.attributes[note]|x".to_string()));
        assert!(seen.contains(&"key log.attributes.key ssn".to_string()));
        assert!(seen.contains(&"key resource.attributes.key service.name".to_string()));
        assert!(!seen.iter().any(|line| line.contains("resource.attributes[service.name]")));
        let seen_again = rewrite_and_record(Signal::Logs, &rewritten).1;
        assert!(seen_again.contains(&"api|ab01|log.body|HELLO JANE".to_string()));
        let text = String::from_utf8_lossy(&rewritten).to_string();
        assert!(text.contains("<REDACTED>") && !text.contains("123-45-6789"));
    }

    struct CodeLocationRecorder {
        seen: Vec<String>,
    }

    impl Visitor for CodeLocationRecorder {
        fn key_rule(&self, _: &str) -> KeyRule {
            KeyRule::Scan
        }
        fn visit_text(&mut self, context: &Context, field: &str, _: &str) -> Option<String> {
            self.seen.push(format!("{field} @ {}", context.code_location));
            None
        }
        fn visit_key(&mut self, _: &Context, _: &str, _: &str) -> Option<String> {
            None
        }
        fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn reads_where_in_the_code_a_record_came_from_by_current_and_old_attribute_names() {
        let mut body = Message::new();
        body.string(1, "x");
        let mut current_names = Message::new();
        current_names
            .message(5, &body)
            .message(6, &key_value("code.file.path", &Value::string("billing/claims.py")))
            .message(6, &key_value("code.line.number", &Value::int(214)))
            .message(6, &key_value("code.function.name", &Value::string("submit_claim")));
        let mut old_names = Message::new();
        old_names.message(5, &body).message(6, &key_value("code.function", &Value::string("send"))).message(6, &key_value("code.namespace", &Value::string("com.clinic.Mailer")));
        let mut no_location = Message::new();
        no_location.message(5, &body);
        let mut scope_logs = Message::new();
        scope_logs.message(2, &current_names).message(2, &old_names).message(2, &no_location);
        let mut resource_logs = Message::new();
        resource_logs.message(1, &resource("api")).message(2, &scope_logs);
        let mut request = Message::new();
        request.message(1, &resource_logs);
        let mut recorder = CodeLocationRecorder { seen: Vec::new() };
        rewrite(Signal::Logs, &request.into_bytes(), &mut recorder).unwrap();
        let seen = recorder.seen;
        assert!(seen.contains(&"log.body @ billing/claims.py:214 (submit_claim)".to_string()), "{seen:?}");
        assert!(seen.contains(&"log.body @ com.clinic.Mailer.send".to_string()), "{seen:?}");
        assert!(seen.contains(&"log.body @ ".to_string()), "{seen:?}");
        assert!(seen.contains(&"resource.attributes[service.name] @ ".to_string()), "{seen:?}");
    }

    #[test]
    fn names_each_signal_by_its_otlp_http_path() {
        for signal in [Signal::Traces, Signal::Logs, Signal::Metrics] {
            assert_eq!(Signal::from_http_path(signal.http_path()), Some(signal));
        }
        assert_eq!(Signal::from_http_path("/v1/profiles"), None);
    }

    #[test]
    fn drops_unknown_fields_and_keeps_the_last_scalar() {
        let mut record = Message::new();
        record.string(4242, "hidden jane doe").string(12, "first").string(12, "second");
        let (rewritten, seen) = rewrite_and_record(Signal::Logs, &logs_request(&record, "api"));
        assert!(!seen.iter().any(|line| line.contains("hidden")));
        assert!(!seen.iter().any(|line| line.contains("first")));
        let text = String::from_utf8_lossy(&rewritten).to_string();
        assert!(!text.contains("hidden") && !text.contains("first") && text.contains("SECOND"));
    }

    #[test]
    fn merges_a_repeated_singular_message_and_its_last_string_wins() {
        let mut first_body = Message::new();
        first_body.string(1, "one");
        let mut second_body = Message::new();
        second_body.string(1, "two");
        let mut record = Message::new();
        record.message(5, &first_body).message(5, &second_body);
        let (rewritten, seen) = rewrite_and_record(Signal::Logs, &logs_request(&record, "api"));
        assert!(seen.contains(&"api||log.body|two".to_string()));
        assert!(!String::from_utf8_lossy(&rewritten).contains("one"));
    }

    #[test]
    fn applies_the_rule_of_the_last_duplicate_key_as_decoders_do() {
        let mut any = Message::new();
        any.string(1, "123-45-6789");
        let mut key_value = Message::new();
        key_value.string(1, "note").string(1, "ssn").message(2, &any);
        let mut record = Message::new();
        record.message(6, &key_value);
        let (rewritten, _) = rewrite_and_record(Signal::Logs, &logs_request(&record, "api"));
        assert!(!String::from_utf8_lossy(&rewritten).contains("6789"));
    }

    #[test]
    fn names_nested_values_by_their_path() {
        let mut leaf = Message::new();
        leaf.string(1, "deep");
        let mut key_value = Message::new();
        key_value.string(1, "address").message(2, &leaf);
        let mut list = Message::new();
        list.message(1, &key_value);
        let mut map = Message::new();
        map.message(6, &list);
        let mut array = Message::new();
        array.message(1, &map);
        let mut outer = Message::new();
        outer.message(5, &array);
        let mut record = Message::new();
        record.message(5, &outer);
        let (_, seen) = rewrite_and_record(Signal::Logs, &logs_request(&record, "api"));
        assert!(seen.contains(&"api||log.body[][address]|deep".to_string()), "{seen:?}");
    }

    #[test]
    fn refuses_bad_input() {
        let mut recorder = UppercasingRecorder { seen: Vec::new() };
        assert_eq!(rewrite(Signal::Logs, &[0x0a, 0x05, 0x01], &mut recorder), Err(Error::Malformed("bad wire format")));
        let resource_logs_as_varint = [0x08, 0x01];
        assert_eq!(rewrite(Signal::Logs, &resource_logs_as_varint, &mut recorder), Err(Error::Malformed("field of the wrong wire type")));
        let mut record = Message::new();
        record.bytes(12, &[0xff, 0xfe]);
        assert_eq!(rewrite(Signal::Logs, &logs_request(&record, "api"), &mut recorder), Err(Error::Malformed("string is not UTF-8")));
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
        assert_eq!(rewrite(Signal::Logs, &logs_request(&record, "api"), &mut recorder), Err(Error::TooDeep));
        assert_eq!(rewrite(Signal::Traces, &[], &mut recorder), Ok(Vec::new()));
    }

    #[test]
    fn asks_about_names_and_other_identifiers_as_keys() {
        let nested = |number: u64, inner: &Message| {
            let mut outer = Message::new();
            outer.message(number, inner);
            outer
        };
        let mut entity = Message::new();
        entity.string(1, "entity-url").string(2, "entity-type").string(3, "id-key").string(4, "description-key");
        let mut scope = Message::new();
        scope.string(1, "scope-name").string(2, "scope-version");
        let request = |record: &Message| {
            let mut scope_items = nested(1, &scope);
            scope_items.message(2, record).string(3, "scope-url");
            let mut resource_items = nested(1, &nested(3, &entity));
            resource_items.message(2, &scope_items).string(3, "resource-url");
            nested(1, &resource_items).into_bytes()
        };
        let mut link = Message::new();
        link.string(3, "link-state");
        let mut span = Message::new();
        span.string(3, "span-state").message(13, &link);
        let mut record = Message::new();
        record.string(3, "severity");
        let mut metric = Message::new();
        metric.string(3, "unit");
        for (signal, item, expected) in [
            (Signal::Traces, &span, vec!["span.trace_state span-state", "span.trace_state link-state"]),
            (Signal::Logs, &record, vec!["log.severity_text severity"]),
            (Signal::Metrics, &metric, vec!["metric.unit unit"]),
        ] {
            let bytes = request(item);
            let (rewritten, seen) = rewrite_and_record(signal, &bytes);
            assert_eq!(rewritten, bytes);
            let everywhere = [
                "schema_url entity-url",
                "resource.entity_refs.type entity-type",
                "resource.entity_refs.key id-key",
                "resource.entity_refs.key description-key",
                "scope.name scope-name",
                "scope.version scope-version",
                "schema_url scope-url",
                "schema_url resource-url",
            ];
            for asked in everywhere.into_iter().chain(expected) {
                assert_eq!(seen.iter().filter(|line| **line == format!("key {asked}")).count(), 1, "{asked}: {seen:?}");
            }
        }
    }

    #[test]
    fn walks_spans_and_metrics() {
        let mut status = Message::new();
        status.string(2, "failed for jane");
        let mut event = Message::new();
        event.string(2, "exception").message(3, &key_value("exception.message", &Value::string("no jane")));
        let mut span = Message::new();
        span.bytes(1, &[1, 2]).bytes(2, &[3]).string(5, "GET /jane").fixed64(7, 5).message(11, &event).message(15, &status);
        let mut scope_spans = Message::new();
        scope_spans.message(2, &span);
        let mut resource_spans = Message::new();
        resource_spans.message(1, &resource("web")).message(2, &scope_spans);
        let mut request = Message::new();
        request.message(1, &resource_spans);
        let (rewritten, seen) = rewrite_and_record(Signal::Traces, &request.into_bytes());
        assert!(seen.contains(&"web|0102|span.name|GET /jane".to_string()));
        assert!(seen.contains(&"web|0102|span.events.name|exception".to_string()));
        assert!(seen.contains(&"web|0102|span.events.attributes[exception.message]|no jane".to_string()));
        assert!(seen.contains(&"web|0102|span.status.message|failed for jane".to_string()));
        assert!(String::from_utf8_lossy(&rewritten).contains("GET /JANE"));

        let mut point = Message::new();
        point.message(7, &key_value("user", &Value::string("jane"))).fixed64(3, 9).double(4, 1.5);
        let mut gauge = Message::new();
        gauge.message(1, &point);
        let mut metric = Message::new();
        metric.string(1, "requests").string(3, "1").message(5, &gauge);
        let mut scope_metrics = Message::new();
        scope_metrics.message(2, &metric);
        let mut resource_metrics = Message::new();
        resource_metrics.message(1, &resource("web")).message(2, &scope_metrics);
        let mut request = Message::new();
        request.message(1, &resource_metrics);
        let (_, seen) = rewrite_and_record(Signal::Metrics, &request.into_bytes());
        assert!(seen.contains(&"web||metric.name|requests".to_string()));
        assert!(seen.contains(&"web||metric.attributes[user]|jane".to_string()));
    }
}
