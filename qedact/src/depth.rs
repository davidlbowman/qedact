//! A bound on how deeply a protobuf message nests, checked before it is decoded.
//!
//! prost's decoder stops at 100 nested messages, and the Collector's at 10,000. A request between
//! the two, such as an attribute 32 maps deep, would be refused here after the Collector took it,
//! and the whole batch lost with it. So qedact decodes without prost's limit, and this check,
//! which doesn't recurse, refuses anything that nests too deeply to decode and walk safely.

/// Whether `buf` nests more than `limit` messages deep.
///
/// The wire format doesn't say which length-delimited fields are messages, so every one is read
/// as if it might be: a string that happens to parse counts as a level too. That can only
/// overestimate the depth, so nothing deeper than `limit` gets through.
pub fn exceeds(buf: &[u8], limit: usize) -> bool {
    // Each frame is a run of bytes being read as a message: where it's up to, and where it ends.
    let mut stack: Vec<(usize, usize)> = vec![(0, buf.len())];
    while let Some(&(pos, end)) = stack.last() {
        if pos >= end {
            stack.pop();
            continue;
        }
        let Some((key, after_key)) = varint(buf, pos, end) else {
            // Not a message after all: a leaf.
            stack.pop();
            continue;
        };
        let next = match key & 7 {
            0 => varint(buf, after_key, end).map(|(_, p)| p),
            1 => Some(after_key + 8).filter(|&p| p <= end),
            5 => Some(after_key + 4).filter(|&p| p <= end),
            2 => match varint(buf, after_key, end) {
                Some((len, start)) if (len as usize) <= end - start => {
                    let child_end = start + len as usize;
                    stack.last_mut().expect("a frame").0 = child_end;
                    if len > 0 {
                        stack.push((start, child_end));
                        if stack.len() > limit {
                            return true;
                        }
                    }
                    continue;
                }
                _ => None,
            },
            _ => None,
        };
        match next {
            Some(p) => stack.last_mut().expect("a frame").0 = p,
            None => {
                stack.pop();
            }
        }
    }
    false
}

/// A varint at `pos`, and where it ends, if one fits before `end`.
fn varint(buf: &[u8], mut pos: usize, end: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *buf.get(pos).filter(|_| pos < end)?;
        pos += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some((value, pos));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::exceeds;
    use crate::otlp;
    use crate::policy::Policy;
    use crate::redact::Collect;
    use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
    use opentelemetry_proto::tonic::common::v1::{
        AnyValue, KeyValue, KeyValueList, any_value::Value,
    };
    use opentelemetry_proto::tonic::trace::v1::{ResourceSpans, ScopeSpans, Span};
    use prost::Message;

    /// A request with one attribute `levels` maps deep.
    fn nested(levels: usize) -> Vec<u8> {
        let mut value = Value::StringValue("Ada Okafor".into());
        for _ in 0..levels {
            value = Value::KvlistValue(KeyValueList {
                values: vec![KeyValue {
                    key: "k".into(),
                    value: Some(AnyValue { value: Some(value) }),
                    ..Default::default()
                }],
            });
        }
        ExportTraceServiceRequest {
            resource_spans: vec![ResourceSpans {
                scope_spans: vec![ScopeSpans {
                    spans: vec![Span {
                        name: "s".into(),
                        attributes: vec![KeyValue {
                            key: "a".into(),
                            value: Some(AnyValue { value: Some(value) }),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }
        .encode_to_vec()
    }

    #[test]
    fn what_the_collector_takes_decodes_and_walks() {
        let policy = Policy::parse(include_str!("../../deploy/qedact.toml")).unwrap();
        // The generator's hostile trick, and the deepest the limit lets through: 6 + 3 × 168
        // levels is 510. A test thread's stack is 2 MiB, as a Tokio worker's is.
        for levels in [32, 168] {
            let bytes = nested(levels);
            assert!(!exceeds(&bytes, crate::MAX_DEPTH), "{levels} levels");
            let mut request = ExportTraceServiceRequest::decode(&bytes[..]).unwrap();
            let mut collect = Collect::new(&policy);
            otlp::traces(&mut request, &policy, &mut collect);
            assert!(collect.texts.iter().any(|t| t == "Ada Okafor"));
        }
        assert!(exceeds(&nested(170), crate::MAX_DEPTH));
    }

    #[test]
    fn a_nesting_bomb_is_refused_without_recursing() {
        // 200,000 levels, each just a key and a length: lengths first, inside out.
        let levels = 200_000;
        let mut lengths = vec![0usize; levels + 1];
        for i in 1..=levels {
            let inner = lengths[i - 1];
            let mut v = Vec::new();
            prost::encoding::encode_varint(inner as u64, &mut v);
            lengths[i] = 1 + v.len() + inner;
        }
        let mut bytes = Vec::with_capacity(lengths[levels]);
        for i in (1..=levels).rev() {
            bytes.push(0x0a);
            prost::encoding::encode_varint(lengths[i - 1] as u64, &mut bytes);
        }
        assert!(exceeds(&bytes, crate::MAX_DEPTH));
    }

    #[test]
    fn flat_and_truncated_input_is_fine() {
        assert!(!exceeds(&[], 4));
        assert!(!exceeds(&[0x0a, 0x05, 0x01], 4));
        assert!(!exceeds(&[0x08, 0x96, 0x01, 0x15, 1, 2, 3, 4], 1));
    }
}
