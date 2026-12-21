//! OTLP/JSON: export requests as JSON, turned into the protobuf that [`crate::rewrite`] reads.
//!
//! The encoding is protobuf's JSON mapping as OTLP specifies it: field names in lowerCamelCase
//! (the .proto's snake_case names are taken too), trace and span ids in hex, other bytes in
//! base64, 64-bit integers as strings or numbers, enums as numbers or by name. Unknown fields are
//! ignored, and `null` is the same as leaving a field out.
//!
//! What [`decode`] writes is already in the canonical form `rewrite` writes: known fields only,
//! in schema order, one value for each singular field. Every field the JSON gives is written,
//! even with its default value, so the presence of an optional field or a oneof's member is kept.

use ::json::Value;

use crate::encode::Message;
use crate::schema::{fields, Enum, Field, Json, Kind, Signal, Ty};
use crate::walk::{Error, MAX_NESTING};

/// How deeply the JSON may nest: each level of an `AnyValue` takes up to four, and the envelope
/// around the deepest value about twenty.
const MAX_JSON_DEPTH: usize = 4 * MAX_NESTING + 32;

/// Reads an OTLP/JSON export request of `signal` and gives it as protobuf: the bytes of the
/// `Export*ServiceRequest` the JSON stands for.
pub fn decode(signal: Signal, input: &[u8]) -> Result<Vec<u8>, Error> {
    let text = core::str::from_utf8(input).map_err(|_| Error::Malformed("JSON is not UTF-8"))?;
    let value = match ::json::parse_nested(text, MAX_JSON_DEPTH) {
        Ok(v) => v,
        Err(e) if e.reason == "nested too deeply" => return Err(Error::TooDeep),
        Err(_) => return Err(Error::Malformed("not JSON")),
    };
    let ty = match signal {
        Signal::Traces => Ty::TracesRequest,
        Signal::Logs => Ty::LogsRequest,
        Signal::Metrics => Ty::MetricsRequest,
    };
    Ok(message(ty, &value)?.into_bytes())
}

/// The JSON answer to an export request: `{}`, or the partial success of `(rejected, message)`.
pub fn encode_response(signal: Signal, partial_success: Option<(u64, &str)>) -> String {
    let Some((rejected, error)) = partial_success else {
        return "{}".to_string();
    };
    let count = match signal {
        Signal::Traces => "rejectedSpans",
        Signal::Logs => "rejectedLogRecords",
        Signal::Metrics => "rejectedDataPoints",
    };
    let mut out = format!("{{\"partialSuccess\":{{\"{count}\":\"{rejected}\",\"errorMessage\":");
    ::json::write_string(&mut out, error);
    out.push_str("}}");
    out
}

/// Whether the JSON key `key` names the field `snake`: as it is, or in lowerCamelCase.
fn named(key: &str, snake: &str) -> bool {
    if key == snake {
        return true;
    }
    let k = key.as_bytes();
    let s = snake.as_bytes();
    let (mut i, mut j) = (0, 0);
    while j < s.len() {
        if s[j] == b'_' && j + 1 < s.len() {
            if i >= k.len() || k[i] != s[j + 1].to_ascii_uppercase() {
                return false;
            }
            i += 1;
            j += 2;
            continue;
        }
        if i >= k.len() || k[i] != s[j] {
            return false;
        }
        i += 1;
        j += 1;
    }
    i == k.len()
}

/// The last value given for the field `snake` in `members`, if any that isn't `null`.
fn member<'a>(members: &'a [(String, Value)], snake: &str) -> Option<&'a Value> {
    let mut found = None;
    for (k, v) in members {
        if named(k, snake) {
            found = Some(v);
        }
    }
    match found {
        Some(Value::Null) => None,
        other => other,
    }
}

fn object(value: &Value) -> Result<&[(String, Value)], Error> {
    match value {
        Value::Object(members) => Ok(members),
        _ => Err(Error::Malformed("expected a JSON object")),
    }
}

fn string(value: &Value) -> Result<&str, Error> {
    match value {
        Value::String(s) => Ok(s),
        _ => Err(Error::Malformed("expected a JSON string")),
    }
}

/// A message of type `ty`, from its JSON object.
fn message(ty: Ty, value: &Value) -> Result<Message, Error> {
    let members = object(value)?;
    let mut out = Message::new();
    for field in fields(ty) {
        let Some(v) = member(members, field.name) else {
            continue;
        };
        if field.repeated {
            let Value::Array(items) = v else {
                return Err(Error::Malformed("expected a JSON array"));
            };
            if matches!(field.kind, Kind::Number(_)) {
                let mut packed = Vec::new();
                for item in items {
                    let v = scalar(field.json, item)?;
                    match field.kind {
                        Kind::Number(0) => wire::write_varint(&mut packed, v),
                        Kind::Number(1) => packed.extend_from_slice(&v.to_le_bytes()),
                        _ => packed.extend_from_slice(&(v as u32).to_le_bytes()),
                    }
                }
                out.bytes(field.number, &packed);
            } else {
                for item in items {
                    if *item == Value::Null {
                        return Err(Error::Malformed("null in a repeated field"));
                    }
                    one(field, item, &mut out)?;
                }
            }
        } else {
            one(field, v, &mut out)?;
        }
    }
    Ok(out)
}

/// One value of `field`.
fn one(field: &Field, value: &Value, out: &mut Message) -> Result<(), Error> {
    match field.kind {
        Kind::Number(wire) => {
            let v = scalar(field.json, value)?;
            match wire {
                0 => out.varint(field.number, v),
                1 => out.fixed64(field.number, v),
                _ => out.fixed32(field.number, v as u32),
            };
        }
        Kind::Text(_) | Kind::Name => {
            out.string(field.number, string(value)?);
        }
        Kind::Bytes => {
            let bytes = if field.json == Json::Hex { hex(string(value)?)? } else { base64(string(value)?)? };
            out.bytes(field.number, &bytes);
        }
        Kind::Message(Ty::KeyValue) => {
            let kv = key_value(value, 0)?;
            out.message(field.number, &kv);
        }
        Kind::Message(Ty::AnyValue) | Kind::Value(_) => {
            let any = any_value(value, 0)?;
            out.message(field.number, &any);
        }
        Kind::Message(inner) => {
            let written = message(inner, value)?;
            out.message(field.number, &written);
        }
    }
    Ok(())
}

/// A `KeyValue`: its key, always written, and its value if it has one.
fn key_value(value: &Value, depth: usize) -> Result<Message, Error> {
    let members = object(value)?;
    let mut out = Message::new();
    let key = match member(members, "key") {
        Some(k) => string(k)?,
        None => "",
    };
    out.string(1, key);
    if let Some(v) = member(members, "value") {
        let any = any_value(v, depth)?;
        out.message(2, &any);
    }
    Ok(out)
}

/// An `AnyValue`: the last member of its oneof that the object gives.
fn any_value(value: &Value, depth: usize) -> Result<Message, Error> {
    if depth >= MAX_NESTING {
        return Err(Error::TooDeep);
    }
    let members = object(value)?;
    const NAMES: [&str; 7] = ["string_value", "bool_value", "int_value", "double_value", "array_value", "kvlist_value", "bytes_value"];
    let mut winner = None;
    for (k, v) in members {
        if *v == Value::Null {
            continue;
        }
        for (i, name) in NAMES.iter().enumerate() {
            if named(k, name) {
                winner = Some((i + 1, v));
            }
        }
    }
    let mut out = Message::new();
    let Some((number, v)) = winner else {
        return Ok(out);
    };
    match number {
        1 => {
            out.string(1, string(v)?);
        }
        2 => match v {
            Value::Bool(b) => {
                out.varint(2, *b as u64);
            }
            _ => return Err(Error::Malformed("expected a JSON boolean")),
        },
        3 => {
            out.varint(3, scalar(Json::Int64, v)?);
        }
        4 => {
            out.double(4, double(v)?);
        }
        5 | 6 => {
            let list = object(v)?;
            let mut written = Message::new();
            if let Some(items) = member(list, "values") {
                let Value::Array(items) = items else {
                    return Err(Error::Malformed("expected a JSON array"));
                };
                for item in items {
                    let inner = if number == 5 { any_value(item, depth + 1)? } else { key_value(item, depth + 1)? };
                    written.message(1, &inner);
                }
            }
            out.message(number as u64, &written);
        }
        _ => {
            out.bytes(7, &base64(string(v)?)?);
        }
    }
    Ok(out)
}

/// One number of the form `json`, as the 64 bits protobuf puts on the wire: a varint's value,
/// or a fixed field's bits.
fn scalar(json: Json, value: &Value) -> Result<u64, Error> {
    let int32 = |v: &Value| signed(v, i32::MIN as i64, i32::MAX as i64);
    Ok(match json {
        Json::Bool => match value {
            Value::Bool(b) => *b as u64,
            _ => return Err(Error::Malformed("expected a JSON boolean")),
        },
        Json::Double => double(value)?.to_bits(),
        Json::Enum(e) => match value {
            Value::String(name) if name.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) => match enum_value(e, name) {
                Some(n) => n as u64,
                None => return Err(Error::Malformed("unknown enum name")),
            },
            _ => int32(value)? as u64,
        },
        Json::Int32 => int32(value)? as u64,
        // Zigzag: 0, -1, 1, -2 ... are 0, 1, 2, 3 ...
        Json::Sint32 => {
            let n = int32(value)?;
            if n < 0 {
                ((-(n + 1)) as u64) * 2 + 1
            } else {
                n as u64 * 2
            }
        }
        Json::Int64 | Json::Sfixed64 => signed(value, i64::MIN, i64::MAX)? as u64,
        Json::Uint32 | Json::Fixed32 => unsigned(value, u32::MAX as u64)?,
        Json::Uint64 | Json::Fixed64 => unsigned(value, u64::MAX)?,
        Json::Plain | Json::Hex | Json::Base64 => return Err(Error::Malformed("not a number field")),
    })
}

/// The text of an integer, given as a JSON number or a string.
fn integer(value: &Value) -> Result<(bool, u64), Error> {
    let text = match value {
        Value::Number(n) => n.as_str(),
        Value::String(s) => s.as_str(),
        _ => return Err(Error::Malformed("expected an integer")),
    };
    let bytes = text.as_bytes();
    let negative = bytes.first() == Some(&b'-');
    let digits = if negative { &bytes[1..] } else { bytes };
    if !digits.is_empty() && digits.iter().all(|b| b.is_ascii_digit()) {
        let mut v: u64 = 0;
        for &b in digits {
            v = match v.checked_mul(10).and_then(|v| v.checked_add((b - b'0') as u64)) {
                Some(v) => v,
                None => return Err(Error::Malformed("integer out of range")),
            };
        }
        return Ok((negative, v));
    }
    // A number like 1e3 or 5.0 is taken if it is a whole number that a double holds exactly.
    if !digits.is_empty() && digits.iter().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-')) {
        if let Ok(f) = text.parse::<f64>() {
            let limit = 9007199254740992.0;
            if f > -limit && f < limit && f == ((f as i64) as f64) {
                let n = f as i64;
                return Ok((n < 0, if n < 0 { (-n) as u64 } else { n as u64 }));
            }
        }
    }
    Err(Error::Malformed("expected an integer"))
}

fn signed(value: &Value, min: i64, max: i64) -> Result<i64, Error> {
    let (negative, magnitude) = integer(value)?;
    let n = if negative {
        if magnitude > (1u64 << 63) {
            return Err(Error::Malformed("integer out of range"));
        }
        if magnitude == (1u64 << 63) {
            i64::MIN
        } else {
            -(magnitude as i64)
        }
    } else {
        if magnitude > i64::MAX as u64 {
            return Err(Error::Malformed("integer out of range"));
        }
        magnitude as i64
    };
    if n < min || n > max {
        return Err(Error::Malformed("integer out of range"));
    }
    Ok(n)
}

fn unsigned(value: &Value, max: u64) -> Result<u64, Error> {
    let (negative, magnitude) = integer(value)?;
    if (negative && magnitude != 0) || magnitude > max {
        return Err(Error::Malformed("integer out of range"));
    }
    Ok(magnitude)
}

/// A double: a JSON number, or a string holding one or `NaN`, `Infinity` or `-Infinity`.
fn double(value: &Value) -> Result<f64, Error> {
    let text = match value {
        Value::Number(n) => n.as_str(),
        Value::String(s) => match s.as_str() {
            "NaN" => return Ok(f64::NAN),
            "Infinity" => return Ok(f64::INFINITY),
            "-Infinity" => return Ok(f64::NEG_INFINITY),
            s => s,
        },
        _ => return Err(Error::Malformed("expected a number")),
    };
    let numeric = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    match text.parse::<f64>() {
        Ok(f) if numeric && f.is_finite() => Ok(f),
        _ => Err(Error::Malformed("expected a number")),
    }
}

/// The value of an enum's member by its name in the .proto.
fn enum_value(e: Enum, name: &str) -> Option<i64> {
    let names: &[&str] = match e {
        Enum::SpanKind => &[
            "SPAN_KIND_UNSPECIFIED",
            "SPAN_KIND_INTERNAL",
            "SPAN_KIND_SERVER",
            "SPAN_KIND_CLIENT",
            "SPAN_KIND_PRODUCER",
            "SPAN_KIND_CONSUMER",
        ],
        Enum::StatusCode => &["STATUS_CODE_UNSET", "STATUS_CODE_OK", "STATUS_CODE_ERROR"],
        Enum::AggregationTemporality => &[
            "AGGREGATION_TEMPORALITY_UNSPECIFIED",
            "AGGREGATION_TEMPORALITY_DELTA",
            "AGGREGATION_TEMPORALITY_CUMULATIVE",
        ],
        Enum::SeverityNumber => {
            // SEVERITY_NUMBER_UNSPECIFIED is 0; then TRACE, TRACE2..TRACE4 are 1 to 4, and so on
            // for DEBUG, INFO, WARN, ERROR and FATAL.
            if name == "SEVERITY_NUMBER_UNSPECIFIED" {
                return Some(0);
            }
            let rest = name.strip_prefix("SEVERITY_NUMBER_")?;
            let levels = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"];
            for (i, level) in levels.iter().enumerate() {
                if let Some(step) = rest.strip_prefix(level) {
                    let step = match step {
                        "" => 0,
                        "2" => 1,
                        "3" => 2,
                        "4" => 3,
                        _ => return None,
                    };
                    return Some((i * 4 + 1 + step) as i64);
                }
            }
            return None;
        }
    };
    names.iter().position(|n| *n == name).map(|i| i as i64)
}

fn hex(text: &str) -> Result<Vec<u8>, Error> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(Error::Malformed("id is not hex"));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        match (nibble(bytes[i]), nibble(bytes[i + 1])) {
            (Some(h), Some(l)) => out.push(h * 16 + l),
            _ => return Err(Error::Malformed("id is not hex")),
        }
        i += 2;
    }
    Ok(out)
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Base64, in the standard or the URL-safe alphabet, with or without padding.
fn base64(text: &str) -> Result<Vec<u8>, Error> {
    let mut bytes = text.as_bytes();
    while bytes.last() == Some(&b'=') {
        bytes = &bytes[..bytes.len() - 1];
    }
    if text.len() - bytes.len() > 2 || (text.len() != bytes.len() && text.len() % 4 != 0) || bytes.len() % 4 == 1 {
        return Err(Error::Malformed("bad base64"));
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return Err(Error::Malformed("bad base64")),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::{rewrite, Ctx, KeyRule, Visitor};

    // The examples of opentelemetry-proto (Apache-2.0), from its examples/ folder.
    const TRACE: &str = include_str!("testdata/trace.json");
    const LOGS: &str = include_str!("testdata/logs.json");
    const METRICS: &str = include_str!("testdata/metrics.json");

    /// Changes nothing, and records each text with its context.
    struct Same {
        seen: Vec<String>,
    }

    impl Visitor for Same {
        fn rule(&self, _: &str) -> KeyRule {
            KeyRule::Scan
        }
        fn text(&mut self, ctx: &Ctx, field: &str, text: &str) -> Option<String> {
            self.seen.push(format!("{}|{}|{}|{}|{}", ctx.service, ctx.trace_id, ctx.span_id, field, text));
            None
        }
        fn key(&mut self, _: &Ctx, _: &str, _: &str) -> Option<String> {
            None
        }
        fn redact(&mut self, _: &Ctx, _: &str) -> Option<String> {
            None
        }
    }

    /// Decodes, walks, and checks that the walk writes back exactly what was decoded.
    fn walk(signal: Signal, json: &str) -> (Vec<u8>, Vec<String>) {
        let bytes = decode(signal, json.as_bytes()).unwrap();
        let mut v = Same { seen: Vec::new() };
        let out = rewrite(signal, &bytes, &mut v).unwrap();
        assert_eq!(out, bytes, "the decoded request isn't canonical");
        (bytes, v.seen)
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    fn log(record: &str) -> String {
        format!("{{\"resourceLogs\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"svc\"}}}}]}},\"scopeLogs\":[{{\"logRecords\":[{record}]}}]}}]}}")
    }

    fn span(span: &str) -> String {
        format!("{{\"resourceSpans\":[{{\"scopeSpans\":[{{\"spans\":[{span}]}}]}}]}}")
    }

    #[test]
    fn decodes_the_trace_example() {
        let (bytes, seen) = walk(Signal::Traces, TRACE);
        let ids = "my.service|5b8efff798038103d269b633813fc60c|eee19b7ec3c1b174";
        assert!(seen.contains(&format!("{ids}|span.name|I'm a server span")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|span.attributes[my.span.attr]|some value")), "{seen:?}");
        assert!(seen.contains(&"my.service|||scope.attributes[my.scope.attribute]|some scope attribute".to_string()), "{seen:?}");
        // startTimeUnixNano, field 7 as fixed64, and kind 2 as field 6.
        let mut start = vec![7 << 3 | 1];
        start.extend_from_slice(&1544712660000000000u64.to_le_bytes());
        assert!(contains(&bytes, &start));
        assert!(contains(&bytes, &[6 << 3, 2]));
        // The parent span id, field 4, in binary.
        assert!(contains(&bytes, &[4 << 3 | 2, 8, 0xee, 0xe1, 0x9b, 0x7e, 0xc3, 0xc1, 0xb1, 0x73]));
    }

    #[test]
    fn decodes_the_logs_example() {
        let (bytes, seen) = walk(Signal::Logs, LOGS);
        let ids = "my.service|5b8efff798038103d269b633813fc60c|eee19b7ec3c1b174";
        assert!(seen.contains(&format!("{ids}|log.body|Example log record")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|log.attributes[array.attribute][]|values")), "{seen:?}");
        assert!(seen.contains(&format!("{ids}|log.attributes[map.attribute][some.map.key]|some value")), "{seen:?}");
        // int.attribute: an AnyValue { int_value: 10 }; double.attribute: 637.704.
        assert!(contains(&bytes, &[0x12, 2, 3 << 3, 10]));
        let mut d = vec![4 << 3 | 1];
        d.extend_from_slice(&637.704f64.to_bits().to_le_bytes());
        assert!(contains(&bytes, &d));
        // severityNumber 10, field 2.
        assert!(contains(&bytes, &[2 << 3, 10]));
    }

    #[test]
    fn decodes_the_metrics_example() {
        let (bytes, seen) = walk(Signal::Metrics, METRICS);
        for name in ["my.counter", "my.gauge", "my.histogram", "my.exponential.histogram"] {
            assert!(seen.contains(&format!("my.service|||metric.name|{name}")), "{seen:?}");
        }
        assert!(seen.contains(&"my.service|||metric.description|I am a Gauge".to_string()), "{seen:?}");
        assert!(seen.contains(&"my.service|||metric.attributes[my.histogram.attr]|some value".to_string()), "{seen:?}");
        // bucketCounts ["1","1"], packed fixed64 in field 6; explicitBounds [1], packed doubles.
        let mut counts = vec![6 << 3 | 2, 16];
        counts.extend_from_slice(&1u64.to_le_bytes());
        counts.extend_from_slice(&1u64.to_le_bytes());
        assert!(contains(&bytes, &counts));
        let mut bounds = vec![7 << 3 | 2, 8];
        bounds.extend_from_slice(&1f64.to_bits().to_le_bytes());
        assert!(contains(&bytes, &bounds));
        // isMonotonic true, aggregationTemporality 1, and the positive buckets' offset 1 as zigzag 2.
        assert!(contains(&bytes, &[2 << 3, 1, 3 << 3, 1]));
        assert!(contains(&bytes, &[8 << 3 | 2, 6, 1 << 3, 2, 2 << 3 | 2, 2, 0, 2]));
    }

    /// What the Collector (contrib 0.167) wrote for telemetrygen's traces, logs and metrics, by its
    /// file exporter: as OTLP/JSON, and as protobuf, here in hex. A request a line. Its protobuf
    /// gives a root span an empty `parent_span_id` that its JSON leaves out, which proto3 reads the
    /// same; the JSON is given one here to match.
    #[test]
    fn decodes_as_the_collector_encodes() {
        let cases = [
            (Signal::Traces, include_str!("testdata/collector_traces.jsonl"), include_str!("testdata/collector_traces.pb.hex")),
            (Signal::Logs, include_str!("testdata/collector_logs.jsonl"), include_str!("testdata/collector_logs.pb.hex")),
            (Signal::Metrics, include_str!("testdata/collector_metrics.jsonl"), include_str!("testdata/collector_metrics.pb.hex")),
        ];
        for (signal, json, pb) in cases {
            let json: Vec<&str> = json.lines().filter(|l| !l.is_empty()).collect();
            let pb: Vec<&str> = pb.lines().filter(|l| !l.is_empty()).collect();
            assert!(!json.is_empty() && json.len() == pb.len(), "{}", signal.name());
            for (i, line) in json.iter().enumerate() {
                let mut v = Same { seen: Vec::new() };
                let canonical = rewrite(signal, &hex(pb[i]).unwrap(), &mut v).unwrap();
                let line = with_empty_parents(line);
                let (decoded, _) = walk(signal, &line);
                assert_eq!(decoded, canonical, "{} line {i}", signal.name());
            }
        }
    }

    /// `"spanId":"…"` straight before `"flags"`, as a root span has it, with `"parentSpanId":""`.
    fn with_empty_parents(line: &str) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(at) = rest.find("\"spanId\":\"") {
            let id_end = at + 10 + 16 + 1;
            out.push_str(&rest[..id_end]);
            rest = &rest[id_end..];
            if rest.starts_with(",\"flags\"") {
                out.push_str(",\"parentSpanId\":\"\"");
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn takes_snake_case_names_and_enum_names() {
        let a = decode(Signal::Traces, span(r#"{"trace_id":"0102","name":"x","kind":"SPAN_KIND_CLIENT","status":{"code":"STATUS_CODE_ERROR"}}"#).as_bytes()).unwrap();
        let b = decode(Signal::Traces, span(r#"{"traceId":"0102","name":"x","kind":3,"status":{"code":2}}"#).as_bytes()).unwrap();
        assert_eq!(a, b);
        let c = decode(Signal::Logs, log(r#"{"severityNumber":"SEVERITY_NUMBER_WARN3"}"#).as_bytes()).unwrap();
        assert!(contains(&c, &[2 << 3, 15]));
        let d = decode(Signal::Logs, log(r#"{"severity_number":"SEVERITY_NUMBER_FATAL4"}"#).as_bytes()).unwrap();
        assert!(contains(&d, &[2 << 3, 24]));
        assert!(decode(Signal::Logs, log(r#"{"severityNumber":"LOUD"}"#).as_bytes()).is_err());
        assert!(decode(Signal::Traces, span(r#"{"kind":"SPAN_KIND_SIDEWAYS"}"#).as_bytes()).is_err());
    }

    #[test]
    fn reads_nested_values_and_bytes() {
        let record = r#"{"body":{"kvlistValue":{"values":[
            {"key":"patient","value":{"kvlistValue":{"values":[
                {"key":"name","value":{"stringValue":"Jane Roe"}},
                {"key":"tags","value":{"arrayValue":{"values":[{"stringValue":"a"},{"intValue":-5},{"boolValue":false},{"doubleValue":"NaN"}]}}},
                {"key":"blob","value":{"bytesValue":"aGVsbG8gamFuZQ=="}},
                {"key":"url","value":{"bytes_value":"-_8"}}
            ]}}}
        ]}}}"#;
        let (bytes, seen) = walk(Signal::Logs, &log(record));
        assert!(seen.contains(&"svc|||log.body[patient][name]|Jane Roe".to_string()), "{seen:?}");
        assert!(seen.contains(&"svc|||log.body[patient][tags][]|a".to_string()), "{seen:?}");
        // bytesValue is scanned as text when it is UTF-8.
        assert!(seen.contains(&"svc|||log.body[patient][blob]|hello jane".to_string()), "{seen:?}");
        assert!(contains(&bytes, &[7 << 3 | 2, 2, 0xfb, 0xff]));
        // intValue -5 as a ten-byte varint.
        assert!(contains(&bytes, &[3 << 3, 0xfb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]));
        let mut nan = vec![4 << 3 | 1];
        nan.extend_from_slice(&f64::NAN.to_bits().to_le_bytes());
        assert!(contains(&bytes, &nan));
    }

    #[test]
    fn reads_big_and_odd_numbers() {
        let (bytes, _) = walk(Signal::Traces, &span(r#"{"startTimeUnixNano":"18446744073709551615","endTimeUnixNano":1e3,"droppedAttributesCount":"7"}"#));
        assert!(contains(&bytes, &[7 << 3 | 1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]));
        assert!(contains(&bytes, &[8 << 3 | 1, 0xe8, 0x03, 0, 0, 0, 0, 0, 0]));
        assert!(contains(&bytes, &[10 << 3, 7]));
        let metric = r#"{"resourceMetrics":[{"scopeMetrics":[{"metrics":[{"name":"m","gauge":{"dataPoints":[
            {"asInt":"-9223372036854775808","asDouble":"Infinity"},{"asDouble":"-Infinity"},{"asDouble":"2.5"}]}}]}]}]}"#;
        let (bytes, _) = walk(Signal::Metrics, metric);
        let mut min = vec![6 << 3 | 1];
        min.extend_from_slice(&i64::MIN.to_le_bytes());
        assert!(contains(&bytes, &min));
        let mut inf = vec![4 << 3 | 1];
        inf.extend_from_slice(&f64::INFINITY.to_bits().to_le_bytes());
        assert!(contains(&bytes, &inf));
        let mut half = vec![4 << 3 | 1];
        half.extend_from_slice(&2.5f64.to_bits().to_le_bytes());
        assert!(contains(&bytes, &half));
        // A negative scale, zigzag-encoded: -3 is 5.
        let exp = r#"{"resourceMetrics":[{"scopeMetrics":[{"metrics":[{"exponentialHistogram":{"dataPoints":[{"scale":-3,"negative":{"offset":"-1","bucketCounts":[300]}}]}}]}]}]}"#;
        let (bytes, _) = walk(Signal::Metrics, exp);
        assert!(contains(&bytes, &[6 << 3, 5]));
        assert!(contains(&bytes, &[9 << 3 | 2, 6, 1 << 3, 1, 2 << 3 | 2, 2, 0xac, 0x02]));
    }

    #[test]
    fn ignores_unknown_fields_and_nulls() {
        let a = decode(Signal::Traces, span(r#"{"name":"x","futureField":{"deep":[1,2,3]},"links":null,"traceState":null}"#).as_bytes()).unwrap();
        let b = decode(Signal::Traces, span(r#"{"name":"x"}"#).as_bytes()).unwrap();
        assert_eq!(a, b);
        // The last copy of a singular field wins.
        let c = decode(Signal::Traces, span(r#"{"name":"first","name":"second"}"#).as_bytes()).unwrap();
        assert!(contains(&c, b"second") && !contains(&c, b"first"));
        assert_eq!(decode(Signal::Logs, b"{}"), Ok(Vec::new()));
    }

    #[test]
    fn refuses_bad_input() {
        let bad = |signal: Signal, text: &str| decode(signal, text.as_bytes()).is_err();
        assert!(bad(Signal::Traces, "not json"));
        assert!(bad(Signal::Traces, "[]"));
        assert!(bad(Signal::Traces, "{\"resourceSpans\":{}}"));
        assert!(bad(Signal::Traces, "{\"resourceSpans\":[1]}"));
        assert!(bad(Signal::Traces, "{\"resourceSpans\":[null]}"));
        assert!(decode(Signal::Traces, &[b'{', 0xff, b'}']).is_err());
        assert!(bad(Signal::Traces, &span(r#"{"traceId":"abc"}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"traceId":"zz"}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"traceId":12}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"name":5}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"startTimeUnixNano":"-1"}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"startTimeUnixNano":"18446744073709551616"}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"startTimeUnixNano":"1.5"}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"startTimeUnixNano":true}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"droppedAttributesCount":4294967296}"#)));
        assert!(bad(Signal::Traces, &span(r#"{"kind":2147483648}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"bytesValue":"a"}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"bytesValue":"ab!c"}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"intValue":"9223372036854775808"}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"boolValue":"true"}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"doubleValue":"inf"}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":{"arrayValue":{"values":{}}}}"#)));
        assert!(bad(Signal::Logs, &log(r#"{"body":"plain"}"#)));
        // Values nested too deeply, by OTLP's limit and by JSON's.
        let mut value = r#"{"stringValue":"x"}"#.to_string();
        for _ in 0..MAX_NESTING {
            value = format!("{{\"arrayValue\":{{\"values\":[{value}]}}}}");
        }
        assert_eq!(decode(Signal::Logs, log(&format!("{{\"body\":{value}}}")).as_bytes()), Err(Error::TooDeep));
        let bomb = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(decode(Signal::Logs, bomb.as_bytes()).is_err());
    }

    #[test]
    fn names_match_in_both_cases() {
        assert!(named("startTimeUnixNano", "start_time_unix_nano"));
        assert!(named("start_time_unix_nano", "start_time_unix_nano"));
        assert!(!named("startTimeUnix", "start_time_unix_nano"));
        assert!(!named("starttimeunixnano", "start_time_unix_nano"));
        assert!(!named("startTimeUnixNanos", "start_time_unix_nano"));
        assert!(named("kvlistValue", "kvlist_value"));
    }

    #[test]
    fn encodes_responses() {
        assert_eq!(encode_response(Signal::Traces, None), "{}");
        assert_eq!(encode_response(Signal::Logs, Some((3, "bad \"x\""))), r#"{"partialSuccess":{"rejectedLogRecords":"3","errorMessage":"bad \"x\""}}"#);
        assert_eq!(encode_response(Signal::Metrics, Some((0, ""))), r#"{"partialSuccess":{"rejectedDataPoints":"0","errorMessage":""}}"#);
        let parsed = ::json::parse(&encode_response(Signal::Traces, Some((12, "dropped")))).unwrap();
        assert_eq!(parsed.get("partialSuccess").and_then(|p| p.get("rejectedSpans")).and_then(|v| v.as_str()), Some("12"));
    }
}
