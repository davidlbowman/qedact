use crate::encode::Message;
use crate::field::{any_value, event, export_request, key_value, list, log_record, resource, resource_items, scope, scope_items, span, status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Internal,
    Server,
    Client,
    Producer,
    Consumer,
}

impl SpanKind {
    fn number(self) -> u64 {
        match self {
            SpanKind::Internal => 1,
            SpanKind::Server => 2,
            SpanKind::Client => 3,
            SpanKind::Producer => 4,
            SpanKind::Consumer => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusCode {
    Ok,
    Error,
}

impl StatusCode {
    fn number(self) -> u64 {
        match self {
            StatusCode::Ok => 1,
            StatusCode::Error => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Debug,
    Info,
    Warn,
    Error,
}

impl Severity {
    pub fn from_text(text: &str) -> Option<Severity> {
        [Severity::Debug, Severity::Info, Severity::Warn, Severity::Error].into_iter().find(|severity| severity.text() == text)
    }

    pub fn number(self) -> u64 {
        match self {
            Severity::Debug => 5,
            Severity::Info => 9,
            Severity::Warn => 13,
            Severity::Error => 17,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Severity::Debug => "DEBUG",
            Severity::Info => "INFO",
            Severity::Warn => "WARN",
            Severity::Error => "ERROR",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value(Message);

impl Value {
    pub fn string(text: &str) -> Value {
        let mut value = Message::new();
        value.string(any_value::STRING, text);
        Value(value)
    }

    pub fn int(number: i64) -> Value {
        let mut value = Message::new();
        value.varint(any_value::INT, number as u64);
        Value(value)
    }

    pub fn double(number: f64) -> Value {
        let mut value = Message::new();
        value.double(any_value::DOUBLE, number);
        Value(value)
    }

    pub fn array(items: &[Value]) -> Value {
        let mut values = Message::new();
        for item in items {
            values.message(list::VALUES, &item.0);
        }
        Value::wrapping(any_value::ARRAY, &values)
    }

    pub fn map(entries: &[(&str, Value)]) -> Value {
        let mut pairs = Message::new();
        for (key, value) in entries {
            pairs.message(list::VALUES, &key_value(key, value));
        }
        Value::wrapping(any_value::KEY_VALUE_LIST, &pairs)
    }

    pub fn as_message(&self) -> &Message {
        &self.0
    }

    fn wrapping(member: u64, list: &Message) -> Value {
        let mut value = Message::new();
        value.message(member, list);
        Value(value)
    }
}

pub fn key_value(key: &str, value: &Value) -> Message {
    let mut pair = Message::new();
    pair.string(key_value::KEY, key).message(key_value::VALUE, &value.0);
    pair
}

pub trait Attributes {
    fn attribute(&mut self, key: &str, value: &Value) -> &mut Self;

    fn string_attribute(&mut self, key: &str, text: &str) -> &mut Self {
        self.attribute(key, &Value::string(text))
    }

    fn int_attribute(&mut self, key: &str, number: i64) -> &mut Self {
        self.attribute(key, &Value::int(number))
    }

    fn double_attribute(&mut self, key: &str, number: f64) -> &mut Self {
        self.attribute(key, &Value::double(number))
    }
}

macro_rules! message_builder {
    ($name:ident, $attributes_field:expr) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name(Message);

        impl $name {
            pub fn as_message(&self) -> &Message {
                &self.0
            }

            pub fn as_message_mut(&mut self) -> &mut Message {
                &mut self.0
            }
        }

        impl Attributes for $name {
            fn attribute(&mut self, key: &str, value: &Value) -> &mut Self {
                self.0.message($attributes_field, &key_value(key, value));
                self
            }
        }
    };
}

message_builder!(Resource, resource::ATTRIBUTES);
message_builder!(Span, span::ATTRIBUTES);
message_builder!(Event, event::ATTRIBUTES);
message_builder!(LogRecord, log_record::ATTRIBUTES);

impl Resource {
    pub fn new() -> Resource {
        Resource::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope(Message);

impl Scope {
    pub fn named(name: &str, version: &str) -> Scope {
        let mut scope = Message::new();
        scope.string(scope::NAME, name).string(scope::VERSION, version);
        Scope(scope)
    }

    pub fn unnamed() -> Scope {
        Scope::default()
    }
}

impl Span {
    pub fn new(trace_id: &[u8], span_id: &[u8]) -> Span {
        let mut span = Message::new();
        span.bytes(span::TRACE_ID, trace_id).bytes(span::SPAN_ID, span_id);
        Span(span)
    }

    pub fn parent(&mut self, parent_span_id: &[u8]) -> &mut Span {
        self.0.bytes(span::PARENT_SPAN_ID, parent_span_id);
        self
    }

    pub fn name(&mut self, name: &str) -> &mut Span {
        self.0.string(span::NAME, name);
        self
    }

    pub fn kind(&mut self, kind: SpanKind) -> &mut Span {
        self.0.varint(span::KIND, kind.number());
        self
    }

    pub fn start(&mut self, nanoseconds: u64) -> &mut Span {
        self.0.fixed64(span::START_TIME, nanoseconds);
        self
    }

    pub fn end(&mut self, nanoseconds: u64) -> &mut Span {
        self.0.fixed64(span::END_TIME, nanoseconds);
        self
    }

    pub fn event(&mut self, event: &Event) -> &mut Span {
        self.0.message(span::EVENTS, &event.0);
        self
    }

    pub fn status(&mut self, code: StatusCode, message: &str) -> &mut Span {
        let mut status = Message::new();
        if !message.is_empty() {
            status.string(status::MESSAGE, message);
        }
        status.varint(status::CODE, code.number());
        self.0.message(span::STATUS, &status);
        self
    }
}

impl Event {
    pub fn new(nanoseconds: u64, name: &str) -> Event {
        let mut event = Message::new();
        event.fixed64(event::TIME, nanoseconds).string(event::NAME, name);
        Event(event)
    }
}

impl LogRecord {
    pub fn new(nanoseconds: u64) -> LogRecord {
        let mut record = Message::new();
        record.fixed64(log_record::TIME, nanoseconds);
        LogRecord(record)
    }

    pub fn severity(&mut self, severity: Severity) -> &mut LogRecord {
        self.0.varint(log_record::SEVERITY_NUMBER, severity.number()).string(log_record::SEVERITY_TEXT, severity.text());
        self
    }

    pub fn body(&mut self, text: &str) -> &mut LogRecord {
        self.0.message(log_record::BODY, &Value::string(text).0);
        self
    }

    pub fn trace_id(&mut self, trace_id: &[u8]) -> &mut LogRecord {
        self.0.bytes(log_record::TRACE_ID, trace_id);
        self
    }

    pub fn span_id(&mut self, span_id: &[u8]) -> &mut LogRecord {
        self.0.bytes(log_record::SPAN_ID, span_id);
        self
    }

    pub fn observed(&mut self, nanoseconds: u64) -> &mut LogRecord {
        self.0.fixed64(log_record::OBSERVED_TIME, nanoseconds);
        self
    }

    pub fn event_name(&mut self, name: &str) -> &mut LogRecord {
        self.0.string(log_record::EVENT_NAME, name);
        self
    }
}

pub fn traces_request(resource: &Resource, scope: &Scope, spans: &[Span]) -> Vec<u8> {
    export_request_of(resource, scope, spans.iter().map(Span::as_message))
}

pub fn logs_request(resource: &Resource, scope: &Scope, records: &[LogRecord]) -> Vec<u8> {
    export_request_of(resource, scope, records.iter().map(LogRecord::as_message))
}

pub fn metrics_request(resource: &Resource, scope: &Scope, metrics: &[Message]) -> Vec<u8> {
    export_request_of(resource, scope, metrics.iter())
}

fn export_request_of<'a>(resource: &Resource, scope: &Scope, items: impl Iterator<Item = &'a Message>) -> Vec<u8> {
    let mut scoped_items = Message::new();
    if scope.0 != Message::new() {
        scoped_items.message(scope_items::SCOPE, &scope.0);
    }
    for item in items {
        scoped_items.message(scope_items::ITEMS, item);
    }
    let mut resource_scoped_items = Message::new();
    resource_scoped_items.message(resource_items::RESOURCE, &resource.0).message(resource_items::SCOPE_ITEMS, &scoped_items);
    let mut request = Message::new();
    request.message(export_request::RESOURCE_ITEMS, &resource_scoped_items);
    request.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::walk::{rewrite, KeyRule, Visitor};
    use crate::Signal;

    struct FieldRecorder {
        seen: Vec<String>,
    }

    impl Visitor for FieldRecorder {
        fn key_rule(&self, _: &str) -> KeyRule {
            KeyRule::Scan
        }
        fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
            self.seen.push(format!("{}|{}|{field}|{text}", context.service, context.span_id));
            None
        }
        fn visit_key(&mut self, _: &Context, _: &str, _: &str) -> Option<String> {
            None
        }
        fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
            None
        }
    }

    fn fields_seen(signal: Signal, request: &[u8]) -> Vec<String> {
        let mut recorder = FieldRecorder { seen: Vec::new() };
        rewrite(signal, request, &mut recorder).unwrap();
        recorder.seen
    }

    fn resource() -> Resource {
        let mut resource = Resource::new();
        resource.string_attribute("service.name", "labs");
        resource
    }

    #[test]
    fn builds_spans_that_the_walker_reads_back_field_by_field() {
        let mut event = Event::new(5, "exception");
        event.string_attribute("exception.message", "no consent for jane");
        let mut span = Span::new(&[1; 16], &[0xab, 0xcd]);
        span.parent(&[9; 8])
            .name("render report")
            .kind(SpanKind::Internal)
            .start(1)
            .end(2)
            .attribute("patient", &Value::map(&[("mrn", Value::string("A-1")), ("tags", Value::array(&[Value::string("vip")]))]))
            .int_attribute("rows", 3)
            .event(&event)
            .status(StatusCode::Error, "failed for jane");
        let seen = fields_seen(Signal::Traces, &traces_request(&resource(), &Scope::named("clinic", "1.0"), &[span]));
        for expected in [
            "labs|abcd|span.name|render report",
            "labs|abcd|span.attributes[patient][mrn]|A-1",
            "labs|abcd|span.attributes[patient][tags][]|vip",
            "labs|abcd|span.events.attributes[exception.message]|no consent for jane",
            "labs|abcd|span.status.message|failed for jane",
        ] {
            assert!(seen.contains(&expected.to_string()), "{expected} not in {seen:?}");
        }
    }

    #[test]
    fn builds_log_records_that_the_walker_reads_back_field_by_field() {
        let mut record = LogRecord::new(7);
        record
            .severity(Severity::Warn)
            .body("lab results ready for jane")
            .trace_id(&[2; 16])
            .span_id(&[0x0f])
            .observed(8)
            .event_name("lab.ready")
            .double_attribute("score", 0.5);
        let seen = fields_seen(Signal::Logs, &logs_request(&resource(), &Scope::unnamed(), &[record]));
        assert!(seen.contains(&"labs|0f|log.body|lab results ready for jane".to_string()), "{seen:?}");
    }

    #[test]
    fn reads_severities_by_their_text() {
        for severity in [Severity::Debug, Severity::Info, Severity::Warn, Severity::Error] {
            assert_eq!(Severity::from_text(severity.text()), Some(severity));
        }
        assert_eq!(Severity::from_text("TRACE"), None);
    }
}
