use ::json::Value;
use otlp_walk::{fields, Kind, MessageType};

use crate::encode::Message;
use crate::field::{any_value, key_value, list};
use crate::schema::{json_fields, wire_type, EnumType, JsonField, JsonForm, Signal};
use crate::walk::{Error, MAX_NESTING};

const JSON_LEVELS_PER_ANY_VALUE: usize = 4;
const JSON_LEVELS_AROUND_DEEPEST_VALUE: usize = 32;
const MAX_JSON_DEPTH: usize = JSON_LEVELS_PER_ANY_VALUE * MAX_NESTING + JSON_LEVELS_AROUND_DEEPEST_VALUE;
const LARGEST_EXACT_DOUBLE_INTEGER: f64 = 9007199254740992.0;

const EXPECTED_ARRAY: Error = Error::Malformed("expected a JSON array");
const EXPECTED_BOOLEAN: Error = Error::Malformed("expected a JSON boolean");
const EXPECTED_INTEGER: Error = Error::Malformed("expected an integer");
const EXPECTED_NUMBER: Error = Error::Malformed("expected a number");
const INTEGER_OUT_OF_RANGE: Error = Error::Malformed("integer out of range");
const BAD_BASE64: Error = Error::Malformed("bad base64");

const SIGNALS_BY_TOP_LEVEL_FIELD: [(Signal, &str); 3] =
    [(Signal::Traces, "resource_spans"), (Signal::Logs, "resource_logs"), (Signal::Metrics, "resource_metrics")];

fn parse(input: &[u8]) -> Result<Value, Error> {
    let text = core::str::from_utf8(input).map_err(|_| Error::Malformed("JSON is not UTF-8"))?;
    match ::json::parse_nested(text, MAX_JSON_DEPTH) {
        Ok(value) => Ok(value),
        Err(error) if error.reason == ::json::NESTED_TOO_DEEPLY => Err(Error::TooDeep),
        Err(_) => Err(Error::Malformed("not JSON")),
    }
}

pub fn decode(signal: Signal, input: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(message(signal.request_type(), &parse(input)?)?.into_bytes())
}

pub fn decode_any_signal(input: &[u8]) -> Result<(Signal, Vec<u8>), Error> {
    let value = parse(input)?;
    let Value::Object(members) = &value else {
        return Err(Error::Malformed("expected a JSON object"));
    };
    let signal = SIGNALS_BY_TOP_LEVEL_FIELD
        .iter()
        .find(|(_, field)| members.iter().any(|(key, _)| json_name_matches(key, field)))
        .map(|(signal, _)| *signal)
        .ok_or(Error::Malformed("no resourceSpans, resourceLogs or resourceMetrics"))?;
    Ok((signal, message(signal.request_type(), &value)?.into_bytes()))
}

pub fn encode_response(signal: Signal, partial_success: Option<(u64, &str)>) -> String {
    let Some((rejected, error_message)) = partial_success else {
        return "{}".to_string();
    };
    let rejected_count_name = match signal {
        Signal::Traces => "rejectedSpans",
        Signal::Logs => "rejectedLogRecords",
        Signal::Metrics => "rejectedDataPoints",
    };
    let mut response = format!("{{\"partialSuccess\":{{\"{rejected_count_name}\":\"{rejected}\",\"errorMessage\":");
    ::json::write_string(&mut response, error_message);
    response.push_str("}}");
    response
}

fn json_name_matches(key: &str, proto_name: &str) -> bool {
    if key == proto_name {
        return true;
    }
    let key = key.as_bytes();
    let proto_name = proto_name.as_bytes();
    let (mut key_at, mut name_at) = (0, 0);
    while name_at < proto_name.len() {
        let (expected, consumed) = if proto_name[name_at] == b'_' && name_at + 1 < proto_name.len() {
            (proto_name[name_at + 1].to_ascii_uppercase(), 2)
        } else {
            (proto_name[name_at], 1)
        };
        if key.get(key_at) != Some(&expected) {
            return false;
        }
        key_at += 1;
        name_at += consumed;
    }
    key_at == key.len()
}

fn last_member<'a>(members: &'a [(String, Value)], proto_name: &str) -> Option<&'a Value> {
    match members.iter().filter(|(key, _)| json_name_matches(key, proto_name)).last() {
        Some((_, Value::Null)) | None => None,
        Some((_, value)) => Some(value),
    }
}

fn expect_object(value: &Value) -> Result<&[(String, Value)], Error> {
    match value {
        Value::Object(members) => Ok(members),
        _ => Err(Error::Malformed("expected a JSON object")),
    }
}

fn expect_string(value: &Value) -> Result<&str, Error> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(Error::Malformed("expected a JSON string")),
    }
}

fn expect_array(value: &Value) -> Result<&[Value], Error> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(EXPECTED_ARRAY),
    }
}

fn message(message_type: MessageType, value: &Value) -> Result<Message, Error> {
    let members = expect_object(value)?;
    let mut output = Message::new();
    for (field, name) in fields(message_type).iter().zip(json_fields(message_type)) {
        let Some(value) = last_member(members, name.proto_name) else {
            continue;
        };
        if !field.repeated {
            write_field(field.kind, name, value, &mut output)?;
            continue;
        }
        let items = expect_array(value)?;
        if let Kind::Number(wire) = field.kind {
            output.bytes(field.number, &packed_numbers(name.json, wire, items)?);
        } else {
            for item in items {
                if *item == Value::Null {
                    return Err(Error::Malformed("null in a repeated field"));
                }
                write_field(field.kind, name, item, &mut output)?;
            }
        }
    }
    Ok(output)
}

fn packed_numbers(json: JsonForm, wire: u8, items: &[Value]) -> Result<Vec<u8>, Error> {
    let mut packed = Vec::new();
    for item in items {
        let bits = wire_bits(json, item)?;
        match wire {
            wire_type::VARINT => protobuf::write_varint(&mut packed, bits),
            wire_type::FIXED64 => packed.extend_from_slice(&bits.to_le_bytes()),
            _ => packed.extend_from_slice(&(bits as u32).to_le_bytes()),
        }
    }
    Ok(packed)
}

fn write_field(kind: Kind, field: &JsonField, value: &Value, output: &mut Message) -> Result<(), Error> {
    match kind {
        Kind::Number(wire) => {
            let bits = wire_bits(field.json, value)?;
            match wire {
                wire_type::VARINT => output.varint(field.number, bits),
                wire_type::FIXED64 => output.fixed64(field.number, bits),
                _ => output.fixed32(field.number, bits as u32),
            };
        }
        Kind::ScannedText(_) => {
            output.string(field.number, expect_string(value)?);
        }
        Kind::Identifier => {
            output.bytes(field.number, &hex::decode(expect_string(value)?).ok_or(Error::Malformed("id is not hex"))?);
        }
        Kind::Nested(MessageType::KeyValue) => {
            output.message(field.number, &key_value(value, 0)?);
        }
        Kind::ScannedAnyValue => {
            output.message(field.number, &any_value(value, 0)?);
        }
        Kind::Nested(inner) => {
            output.message(field.number, &message(inner, value)?);
        }
    }
    Ok(())
}

fn key_value(value: &Value, depth: usize) -> Result<Message, Error> {
    let members = expect_object(value)?;
    let mut output = Message::new();
    let key = match last_member(members, "key") {
        Some(key) => expect_string(key)?,
        None => "",
    };
    output.string(key_value::KEY, key);
    if let Some(value) = last_member(members, "value") {
        output.message(key_value::VALUE, &any_value(value, depth)?);
    }
    Ok(output)
}

fn any_value(value: &Value, depth: usize) -> Result<Message, Error> {
    if depth >= MAX_NESTING {
        return Err(Error::TooDeep);
    }
    let members = expect_object(value)?;
    let mut winner = None;
    for (key, member) in members.iter().filter(|(_, member)| *member != Value::Null) {
        if let Some(index) = any_value::NAMES.iter().rposition(|name| json_name_matches(key, name)) {
            winner = Some((index as u64 + 1, member));
        }
    }
    let mut output = Message::new();
    let Some((number, member)) = winner else {
        return Ok(output);
    };
    match number {
        any_value::STRING => {
            output.string(any_value::STRING, expect_string(member)?);
        }
        any_value::BOOL => {
            output.varint(any_value::BOOL, wire_bits(JsonForm::Bool, member)?);
        }
        any_value::INT => {
            output.varint(any_value::INT, wire_bits(JsonForm::Int64, member)?);
        }
        any_value::DOUBLE => {
            output.double(any_value::DOUBLE, double(member)?);
        }
        any_value::ARRAY | any_value::KEY_VALUE_LIST => {
            let mut list = Message::new();
            if let Some(items) = last_member(expect_object(member)?, "values") {
                for item in expect_array(items)? {
                    let written = if number == any_value::ARRAY { any_value(item, depth + 1)? } else { key_value(item, depth + 1)? };
                    list.message(list::VALUES, &written);
                }
            }
            output.message(number, &list);
        }
        _ => {
            output.bytes(any_value::BYTES, &base64::decode(expect_string(member)?).ok_or(BAD_BASE64)?);
        }
    }
    Ok(output)
}

fn zigzag(value: i64) -> u64 {
    if value < 0 {
        ((-(value + 1)) as u64) * 2 + 1
    } else {
        value as u64 * 2
    }
}

fn wire_bits(json: JsonForm, value: &Value) -> Result<u64, Error> {
    let int32 = |value: &Value| signed_in_range(value, i32::MIN as i64, i32::MAX as i64);
    Ok(match json {
        JsonForm::Bool => match value {
            Value::Bool(flag) => *flag as u64,
            _ => return Err(EXPECTED_BOOLEAN),
        },
        JsonForm::Double => double(value)?.to_bits(),
        JsonForm::Enum(enum_type) => match value {
            Value::String(name) if name.bytes().next().is_some_and(|first| first.is_ascii_uppercase()) => match enum_value(enum_type, name) {
                Some(number) => number as u64,
                None => return Err(Error::Malformed("unknown enum name")),
            },
            _ => int32(value)? as u64,
        },
        JsonForm::Sint32 => zigzag(int32(value)?),
        JsonForm::Int64 | JsonForm::Sfixed64 => signed_in_range(value, i64::MIN, i64::MAX)? as u64,
        JsonForm::Uint32 | JsonForm::Fixed32 => unsigned_up_to(value, u32::MAX as u64)?,
        JsonForm::Uint64 | JsonForm::Fixed64 => unsigned_up_to(value, u64::MAX)?,
        JsonForm::AsKind | JsonForm::HexBytes => return Err(Error::Malformed("not a number field")),
    })
}

fn looks_numeric(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-'))
}

fn sign_and_magnitude(value: &Value) -> Result<(bool, u64), Error> {
    let text = match value {
        Value::Number(digits) => digits.as_str(),
        Value::String(text) => text.as_str(),
        _ => return Err(EXPECTED_INTEGER),
    };
    let negative = text.starts_with('-');
    let digits = if negative { &text[1..] } else { text };
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        let magnitude = digits.bytes().try_fold(0u64, |total, byte| total.checked_mul(10)?.checked_add((byte - b'0') as u64)).ok_or(INTEGER_OUT_OF_RANGE)?;
        return Ok((negative, magnitude));
    }
    if looks_numeric(digits) {
        if let Ok(float) = text.parse::<f64>() {
            let whole = float as i64;
            if float > -LARGEST_EXACT_DOUBLE_INTEGER && float < LARGEST_EXACT_DOUBLE_INTEGER && float == whole as f64 {
                return Ok((whole < 0, if whole < 0 { (-whole) as u64 } else { whole as u64 }));
            }
        }
    }
    Err(EXPECTED_INTEGER)
}

fn signed_in_range(value: &Value, min: i64, max: i64) -> Result<i64, Error> {
    let (negative, magnitude) = sign_and_magnitude(value)?;
    const I64_MIN_MAGNITUDE: u64 = 1 << 63;
    let signed = match (negative, magnitude) {
        (true, I64_MIN_MAGNITUDE) => i64::MIN,
        (_, magnitude) if magnitude >= I64_MIN_MAGNITUDE => return Err(INTEGER_OUT_OF_RANGE),
        (true, magnitude) => -(magnitude as i64),
        (false, magnitude) => magnitude as i64,
    };
    if signed < min || signed > max {
        return Err(INTEGER_OUT_OF_RANGE);
    }
    Ok(signed)
}

fn unsigned_up_to(value: &Value, max: u64) -> Result<u64, Error> {
    let (negative, magnitude) = sign_and_magnitude(value)?;
    if (negative && magnitude != 0) || magnitude > max {
        return Err(INTEGER_OUT_OF_RANGE);
    }
    Ok(magnitude)
}

fn double(value: &Value) -> Result<f64, Error> {
    let text = match value {
        Value::Number(digits) => digits.as_str(),
        Value::String(text) => match text.as_str() {
            "NaN" => return Ok(f64::NAN),
            "Infinity" => return Ok(f64::INFINITY),
            "-Infinity" => return Ok(f64::NEG_INFINITY),
            other => other,
        },
        _ => return Err(EXPECTED_NUMBER),
    };
    match text.parse::<f64>() {
        Ok(number) if looks_numeric(text) && number.is_finite() => Ok(number),
        _ => Err(EXPECTED_NUMBER),
    }
}

fn severity_number(name: &str) -> Option<i64> {
    const LEVELS: [&str; 6] = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"];
    const STEPS_PER_LEVEL: usize = 4;
    if name == "SEVERITY_NUMBER_UNSPECIFIED" {
        return Some(0);
    }
    let level_and_step = name.strip_prefix("SEVERITY_NUMBER_")?;
    for (level_index, level) in LEVELS.iter().enumerate() {
        if let Some(step) = level_and_step.strip_prefix(level) {
            let step = match step {
                "" => 0,
                "2" => 1,
                "3" => 2,
                "4" => 3,
                _ => return None,
            };
            return Some((level_index * STEPS_PER_LEVEL + 1 + step) as i64);
        }
    }
    None
}

fn enum_value(enum_type: EnumType, name: &str) -> Option<i64> {
    let names: &[&str] = match enum_type {
        EnumType::SpanKind => &[
            "SPAN_KIND_UNSPECIFIED",
            "SPAN_KIND_INTERNAL",
            "SPAN_KIND_SERVER",
            "SPAN_KIND_CLIENT",
            "SPAN_KIND_PRODUCER",
            "SPAN_KIND_CONSUMER",
        ],
        EnumType::StatusCode => &["STATUS_CODE_UNSET", "STATUS_CODE_OK", "STATUS_CODE_ERROR"],
        EnumType::AggregationTemporality => &[
            "AGGREGATION_TEMPORALITY_UNSPECIFIED",
            "AGGREGATION_TEMPORALITY_DELTA",
            "AGGREGATION_TEMPORALITY_CUMULATIVE",
        ],
        EnumType::SeverityNumber => return severity_number(name),
    };
    names.iter().position(|candidate| *candidate == name).map(|index| index as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::walk::{rewrite, KeyRule, Visitor};

    const OPENTELEMETRY_PROTO_TRACE_EXAMPLE: &str = include_str!("testdata/trace.json");
    const OPENTELEMETRY_PROTO_LOGS_EXAMPLE: &str = include_str!("testdata/logs.json");
    const OPENTELEMETRY_PROTO_METRICS_EXAMPLE: &str = include_str!("testdata/metrics.json");

    struct Recorder {
        seen: Vec<String>,
    }

    impl Visitor for Recorder {
        fn key_rule(&self, _: &str) -> KeyRule {
            KeyRule::Scan
        }
        fn visit_text(&mut self, context: &Context, field: &str, text: &str) -> Option<String> {
            self.seen.push(format!("{}|{}|{}|{}|{}", context.service, context.trace_id, context.span_id, field, text));
            None
        }
        fn visit_key(&mut self, _: &Context, _: &str, _: &str) -> Option<String> {
            None
        }
        fn redaction(&mut self, _: &Context, _: &str) -> Option<String> {
            None
        }
    }

    fn decode_and_check_canonical(signal: Signal, json: &str) -> (Vec<u8>, Vec<String>) {
        let bytes = decode(signal, json.as_bytes()).unwrap();
        let mut recorder = Recorder { seen: Vec::new() };
        let rewritten = rewrite(signal, &bytes, &mut recorder).unwrap();
        assert_eq!(rewritten, bytes, "the decoded request isn't canonical");
        (bytes, recorder.seen)
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|window| window == needle)
    }

    fn logs_request(record: &str) -> String {
        format!("{{\"resourceLogs\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"svc\"}}}}]}},\"scopeLogs\":[{{\"logRecords\":[{record}]}}]}}]}}")
    }

    fn traces_request(span: &str) -> String {
        format!("{{\"resourceSpans\":[{{\"scopeSpans\":[{{\"spans\":[{span}]}}]}}]}}")
    }

    fn fixed64_field(number: u8, bits: u64) -> Vec<u8> {
        let mut field = vec![number << 3 | wire_type::FIXED64];
        field.extend_from_slice(&bits.to_le_bytes());
        field
    }

    #[test]
    fn decodes_any_signal_by_its_top_level_field() {
        let logs = logs_request(r#"{"body":{"stringValue":"hello"}}"#);
        assert_eq!(decode_any_signal(logs.as_bytes()).unwrap(), (Signal::Logs, decode(Signal::Logs, logs.as_bytes()).unwrap()));
        let traces = traces_request(r#"{"name":"GET /"}"#);
        assert_eq!(decode_any_signal(traces.as_bytes()).unwrap().0, Signal::Traces);
        assert_eq!(decode_any_signal(br#"{"resource_metrics":[]}"#).unwrap().0, Signal::Metrics);
        assert!(decode_any_signal(br#"{"spans":[]}"#).is_err());
        assert!(decode_any_signal(b"[]").is_err());
    }

    #[test]
    fn decodes_the_trace_example() {
        let (bytes, seen) = decode_and_check_canonical(Signal::Traces, OPENTELEMETRY_PROTO_TRACE_EXAMPLE);
        let ids = "my.service|5b8efff798038103d269b633813fc60c|eee19b7ec3c1b174";
        assert!(seen.contains(&format!("{ids}|span.name|I'm a server span")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|span.attributes[my.span.attr]|some value")), "{seen:?}");
        assert!(seen.contains(&"my.service|||scope.attributes[my.scope.attribute]|some scope attribute".to_string()), "{seen:?}");
        let start_time_field = 7;
        let kind_field = 6;
        let parent_span_id_field = 4;
        assert!(contains(&bytes, &fixed64_field(start_time_field, 1544712660000000000)));
        assert!(contains(&bytes, &[kind_field << 3, 2]));
        assert!(contains(&bytes, &[parent_span_id_field << 3 | 2, 8, 0xee, 0xe1, 0x9b, 0x7e, 0xc3, 0xc1, 0xb1, 0x73]));
    }

    #[test]
    fn decodes_the_logs_example() {
        let (bytes, seen) = decode_and_check_canonical(Signal::Logs, OPENTELEMETRY_PROTO_LOGS_EXAMPLE);
        let ids = "my.service|5b8efff798038103d269b633813fc60c|eee19b7ec3c1b174";
        assert!(seen.contains(&format!("{ids}|log.body|Example log record")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|log.attributes[array.attribute][]|values")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|log.attributes[map.attribute][some.map.key]|some value")), "{seen:?}");
        let int_attribute_value = [0x12, 2, 3 << 3, 10];
        assert!(contains(&bytes, &int_attribute_value));
        assert!(contains(&bytes, &fixed64_field(4, 637.704f64.to_bits())));
        let severity_number_field = 2;
        assert!(contains(&bytes, &[severity_number_field << 3, 10]));
    }

    #[test]
    fn decodes_the_metrics_example() {
        let (bytes, seen) = decode_and_check_canonical(Signal::Metrics, OPENTELEMETRY_PROTO_METRICS_EXAMPLE);
        for name in ["my.counter", "my.gauge", "my.histogram", "my.exponential.histogram"] {
            assert!(seen.contains(&format!("my.service|||metric.name|{name}")), "{seen:?}");
        }
        assert!(seen.contains(&"my.service|||metric.description|I am a Gauge".to_string()), "{seen:?}");
        assert!(seen.contains(&"my.service|||metric.attributes[my.histogram.attr]|some value".to_string()), "{seen:?}");
        let mut packed_bucket_counts = vec![6 << 3 | 2, 16];
        packed_bucket_counts.extend_from_slice(&1u64.to_le_bytes());
        packed_bucket_counts.extend_from_slice(&1u64.to_le_bytes());
        assert!(contains(&bytes, &packed_bucket_counts));
        let mut packed_explicit_bounds = vec![7 << 3 | 2, 8];
        packed_explicit_bounds.extend_from_slice(&1f64.to_bits().to_le_bytes());
        assert!(contains(&bytes, &packed_explicit_bounds));
        let monotonic_cumulative_sum = [2 << 3, 1, 3 << 3, 1];
        assert!(contains(&bytes, &monotonic_cumulative_sum));
        let positive_buckets_with_zigzag_offset_one = [8 << 3 | 2, 6, 1 << 3, 2, 2 << 3 | 2, 2, 0, 2];
        assert!(contains(&bytes, &positive_buckets_with_zigzag_offset_one));
    }

    fn with_empty_parent_span_ids_on_root_spans(line: &str) -> String {
        const SPAN_ID_MEMBER: &str = "\"spanId\":\"";
        const HEX_SPAN_ID_LENGTH: usize = 16;
        let mut output = String::new();
        let mut rest = line;
        while let Some(at) = rest.find(SPAN_ID_MEMBER) {
            let id_end = at + SPAN_ID_MEMBER.len() + HEX_SPAN_ID_LENGTH + 1;
            output.push_str(&rest[..id_end]);
            rest = &rest[id_end..];
            if rest.starts_with(",\"flags\"") {
                output.push_str(",\"parentSpanId\":\"\"");
            }
        }
        output.push_str(rest);
        output
    }

    #[test]
    fn decodes_as_the_collector_encodes_telemetrygen_output() {
        let cases = [
            (Signal::Traces, include_str!("testdata/collector_traces.jsonl"), include_str!("testdata/collector_traces.pb.hex")),
            (Signal::Logs, include_str!("testdata/collector_logs.jsonl"), include_str!("testdata/collector_logs.pb.hex")),
            (Signal::Metrics, include_str!("testdata/collector_metrics.jsonl"), include_str!("testdata/collector_metrics.pb.hex")),
        ];
        for (signal, json_lines, protobuf_lines) in cases {
            let json_lines: Vec<&str> = json_lines.lines().filter(|line| !line.is_empty()).collect();
            let protobuf_lines: Vec<&str> = protobuf_lines.lines().filter(|line| !line.is_empty()).collect();
            assert!(!json_lines.is_empty() && json_lines.len() == protobuf_lines.len(), "{}", signal.name());
            for (json_line, protobuf_line) in json_lines.iter().zip(&protobuf_lines) {
                let mut recorder = Recorder { seen: Vec::new() };
                let canonical = rewrite(signal, &hex::decode(protobuf_line).unwrap(), &mut recorder).unwrap();
                let (decoded, _) = decode_and_check_canonical(signal, &with_empty_parent_span_ids_on_root_spans(json_line));
                assert_eq!(decoded, canonical, "{}: {json_line}", signal.name());
            }
        }
    }

    #[test]
    fn takes_snake_case_names_and_enum_names() {
        let by_name = decode(Signal::Traces, traces_request(r#"{"trace_id":"0102","name":"x","kind":"SPAN_KIND_CLIENT","status":{"code":"STATUS_CODE_ERROR"}}"#).as_bytes()).unwrap();
        let by_number = decode(Signal::Traces, traces_request(r#"{"traceId":"0102","name":"x","kind":3,"status":{"code":2}}"#).as_bytes()).unwrap();
        assert_eq!(by_name, by_number);
        let warn3 = decode(Signal::Logs, logs_request(r#"{"severityNumber":"SEVERITY_NUMBER_WARN3"}"#).as_bytes()).unwrap();
        assert!(contains(&warn3, &[2 << 3, 15]));
        let fatal4 = decode(Signal::Logs, logs_request(r#"{"severity_number":"SEVERITY_NUMBER_FATAL4"}"#).as_bytes()).unwrap();
        assert!(contains(&fatal4, &[2 << 3, 24]));
        assert!(decode(Signal::Logs, logs_request(r#"{"severityNumber":"LOUD"}"#).as_bytes()).is_err());
        assert!(decode(Signal::Traces, traces_request(r#"{"kind":"SPAN_KIND_SIDEWAYS"}"#).as_bytes()).is_err());
    }

    #[test]
    fn reads_nested_values_and_scans_utf8_bytes_as_text() {
        let record = r#"{"body":{"kvlistValue":{"values":[
            {"key":"patient","value":{"kvlistValue":{"values":[
                {"key":"name","value":{"stringValue":"Jane Roe"}},
                {"key":"tags","value":{"arrayValue":{"values":[{"stringValue":"a"},{"intValue":-5},{"boolValue":false},{"doubleValue":"NaN"}]}}},
                {"key":"blob","value":{"bytesValue":"aGVsbG8gamFuZQ=="}},
                {"key":"url","value":{"bytes_value":"-_8"}}
            ]}}}
        ]}}}"#;
        let (bytes, seen) = decode_and_check_canonical(Signal::Logs, &logs_request(record));
        assert!(seen.contains(&"svc|||log.body[patient][name]|Jane Roe".to_string()), "{seen:?}");
        assert!(seen.contains(&"svc|||log.body[patient][tags][]|a".to_string()), "{seen:?}");
        assert!(seen.contains(&"svc|||log.body[patient][blob]|hello jane".to_string()), "{seen:?}");
        assert!(contains(&bytes, &[7 << 3 | 2, 2, 0xfb, 0xff]));
        let minus_five_as_ten_byte_varint = [3 << 3, 0xfb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert!(contains(&bytes, &minus_five_as_ten_byte_varint));
        assert!(contains(&bytes, &fixed64_field(4, f64::NAN.to_bits())));
    }

    #[test]
    fn reads_big_and_odd_numbers() {
        let (bytes, _) = decode_and_check_canonical(Signal::Traces, &traces_request(r#"{"startTimeUnixNano":"18446744073709551615","endTimeUnixNano":1e3,"droppedAttributesCount":"7"}"#));
        assert!(contains(&bytes, &fixed64_field(7, u64::MAX)));
        assert!(contains(&bytes, &fixed64_field(8, 1000)));
        assert!(contains(&bytes, &[10 << 3, 7]));
        let gauge = r#"{"resourceMetrics":[{"scopeMetrics":[{"metrics":[{"name":"m","gauge":{"dataPoints":[
            {"asInt":"-9223372036854775808","asDouble":"Infinity"},{"asDouble":"-Infinity"},{"asDouble":"2.5"}]}}]}]}]}"#;
        let (bytes, _) = decode_and_check_canonical(Signal::Metrics, gauge);
        assert!(contains(&bytes, &fixed64_field(6, i64::MIN as u64)));
        assert!(contains(&bytes, &fixed64_field(4, f64::INFINITY.to_bits())));
        assert!(contains(&bytes, &fixed64_field(4, 2.5f64.to_bits())));
        let negative_scale = r#"{"resourceMetrics":[{"scopeMetrics":[{"metrics":[{"exponentialHistogram":{"dataPoints":[{"scale":-3,"negative":{"offset":"-1","bucketCounts":[300]}}]}}]}]}]}"#;
        let (bytes, _) = decode_and_check_canonical(Signal::Metrics, negative_scale);
        let scale_minus_three_as_zigzag_five = [6 << 3, 5];
        assert!(contains(&bytes, &scale_minus_three_as_zigzag_five));
        assert!(contains(&bytes, &[9 << 3 | 2, 6, 1 << 3, 1, 2 << 3 | 2, 2, 0xac, 0x02]));
    }

    #[test]
    fn ignores_unknown_fields_and_nulls_and_keeps_the_last_duplicate() {
        let with_extras = decode(Signal::Traces, traces_request(r#"{"name":"x","futureField":{"deep":[1,2,3]},"links":null,"traceState":null}"#).as_bytes()).unwrap();
        let plain = decode(Signal::Traces, traces_request(r#"{"name":"x"}"#).as_bytes()).unwrap();
        assert_eq!(with_extras, plain);
        let duplicated = decode(Signal::Traces, traces_request(r#"{"name":"first","name":"second"}"#).as_bytes()).unwrap();
        assert!(contains(&duplicated, b"second") && !contains(&duplicated, b"first"));
        assert_eq!(decode(Signal::Logs, b"{}"), Ok(Vec::new()));
    }

    #[test]
    fn refuses_bad_input() {
        let refused = |signal: Signal, text: &str| decode(signal, text.as_bytes()).is_err();
        assert!(refused(Signal::Traces, "not json"));
        assert!(refused(Signal::Traces, "[]"));
        assert!(refused(Signal::Traces, "{\"resourceSpans\":{}}"));
        assert!(refused(Signal::Traces, "{\"resourceSpans\":[1]}"));
        assert!(refused(Signal::Traces, "{\"resourceSpans\":[null]}"));
        assert!(decode(Signal::Traces, &[b'{', 0xff, b'}']).is_err());
        assert!(refused(Signal::Traces, &traces_request(r#"{"traceId":"abc"}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"traceId":"zz"}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"traceId":12}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"name":5}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"startTimeUnixNano":"-1"}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"startTimeUnixNano":"18446744073709551616"}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"startTimeUnixNano":"1.5"}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"startTimeUnixNano":true}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"droppedAttributesCount":4294967296}"#)));
        assert!(refused(Signal::Traces, &traces_request(r#"{"kind":2147483648}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"bytesValue":"a"}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"bytesValue":"ab!c"}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"intValue":"9223372036854775808"}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"boolValue":"true"}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"doubleValue":"inf"}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":{"arrayValue":{"values":{}}}}"#)));
        assert!(refused(Signal::Logs, &logs_request(r#"{"body":"plain"}"#)));
        let mut value = r#"{"stringValue":"x"}"#.to_string();
        for _ in 0..MAX_NESTING {
            value = format!("{{\"arrayValue\":{{\"values\":[{value}]}}}}");
        }
        assert_eq!(decode(Signal::Logs, logs_request(&format!("{{\"body\":{value}}}")).as_bytes()), Err(Error::TooDeep));
        let bracket_bomb = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(decode(Signal::Logs, bracket_bomb.as_bytes()).is_err());
    }

    #[test]
    fn matches_names_in_snake_case_and_lower_camel_case() {
        assert!(json_name_matches("startTimeUnixNano", "start_time_unix_nano"));
        assert!(json_name_matches("start_time_unix_nano", "start_time_unix_nano"));
        assert!(!json_name_matches("startTimeUnix", "start_time_unix_nano"));
        assert!(!json_name_matches("starttimeunixnano", "start_time_unix_nano"));
        assert!(!json_name_matches("startTimeUnixNanos", "start_time_unix_nano"));
        assert!(json_name_matches("kvlistValue", "kvlist_value"));
    }

    #[test]
    fn encodes_responses() {
        assert_eq!(encode_response(Signal::Traces, None), "{}");
        assert_eq!(encode_response(Signal::Logs, Some((3, "bad \"x\""))), r#"{"partialSuccess":{"rejectedLogRecords":"3","errorMessage":"bad \"x\""}}"#);
        assert_eq!(encode_response(Signal::Metrics, Some((0, ""))), r#"{"partialSuccess":{"rejectedDataPoints":"0","errorMessage":""}}"#);
        let parsed = ::json::parse(&encode_response(Signal::Traces, Some((12, "dropped")))).unwrap();
        assert_eq!(parsed.get("partialSuccess").and_then(|partial| partial.get("rejectedSpans")).and_then(Value::as_str), Some("12"));
    }
}
