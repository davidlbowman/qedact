//! Visits every string in an OTLP request that an app could have put PHI in.
//!
//! A walk covers resource and scope attributes, span names, attributes, events, links and status
//! messages, log bodies, attributes and event names, and metric names, descriptions, data point
//! and exemplar attributes. Attribute keys are visited too, and values nested in arrays and maps.
//! Ids, timestamps, numbers and enums are left alone: they hold no text.

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::common::v1::{
    AnyValue, InstrumentationScope, KeyValue, any_value::Value,
};
use opentelemetry_proto::tonic::metrics::v1::{Exemplar, metric::Data};
use opentelemetry_proto::tonic::resource::v1::Resource;

use crate::policy::Policy;

/// Where a string was found, for a finding's report. It never holds the string itself.
#[derive(Clone, Default)]
pub struct Ctx {
    pub signal: &'static str,
    pub service: String,
    pub instance: String,
    pub trace_id: Vec<u8>,
    pub span_id: Vec<u8>,
}

pub trait Visitor {
    /// A string that may hold PHI. `field` says where it is, as `span.attributes[url.query]`.
    fn text(&mut self, text: &mut String, field: &str, ctx: &Ctx);
    /// An attribute key. Keys are scanned only for unambiguous kinds of identifier.
    fn key(&mut self, key: &mut String, field: &str, ctx: &Ctx);
    /// A value under a key that the policy redacts whole.
    fn sensitive(&mut self, value: &mut AnyValue, field: &str, ctx: &Ctx);
}

pub fn traces(req: &mut ExportTraceServiceRequest, policy: &Policy, v: &mut dyn Visitor) {
    for rs in &mut req.resource_spans {
        let mut ctx = resource_ctx("traces", rs.resource.as_ref());
        if let Some(r) = &mut rs.resource {
            attributes(&mut r.attributes, "resource.attributes", policy, v, &ctx);
        }
        for ss in &mut rs.scope_spans {
            scope(ss.scope.as_mut(), policy, v, &ctx);
            for span in &mut ss.spans {
                ctx.trace_id.clone_from(&span.trace_id);
                ctx.span_id.clone_from(&span.span_id);
                v.text(&mut span.name, "span.name", &ctx);
                attributes(&mut span.attributes, "span.attributes", policy, v, &ctx);
                for event in &mut span.events {
                    v.text(&mut event.name, "span.events.name", &ctx);
                    attributes(
                        &mut event.attributes,
                        "span.events.attributes",
                        policy,
                        v,
                        &ctx,
                    );
                }
                for link in &mut span.links {
                    attributes(
                        &mut link.attributes,
                        "span.links.attributes",
                        policy,
                        v,
                        &ctx,
                    );
                }
                if let Some(status) = &mut span.status {
                    v.text(&mut status.message, "span.status.message", &ctx);
                }
            }
        }
    }
}

pub fn logs(req: &mut ExportLogsServiceRequest, policy: &Policy, v: &mut dyn Visitor) {
    for rl in &mut req.resource_logs {
        let mut ctx = resource_ctx("logs", rl.resource.as_ref());
        if let Some(r) = &mut rl.resource {
            attributes(&mut r.attributes, "resource.attributes", policy, v, &ctx);
        }
        for sl in &mut rl.scope_logs {
            scope(sl.scope.as_mut(), policy, v, &ctx);
            for record in &mut sl.log_records {
                ctx.trace_id.clone_from(&record.trace_id);
                ctx.span_id.clone_from(&record.span_id);
                if let Some(body) = &mut record.body {
                    any_value(body, "log.body", policy, v, &ctx);
                }
                attributes(&mut record.attributes, "log.attributes", policy, v, &ctx);
                v.text(&mut record.event_name, "log.event_name", &ctx);
            }
        }
    }
}

pub fn metrics(req: &mut ExportMetricsServiceRequest, policy: &Policy, v: &mut dyn Visitor) {
    for rm in &mut req.resource_metrics {
        let ctx = resource_ctx("metrics", rm.resource.as_ref());
        if let Some(r) = &mut rm.resource {
            attributes(&mut r.attributes, "resource.attributes", policy, v, &ctx);
        }
        for sm in &mut rm.scope_metrics {
            scope(sm.scope.as_mut(), policy, v, &ctx);
            for metric in &mut sm.metrics {
                v.text(&mut metric.name, "metric.name", &ctx);
                v.text(&mut metric.description, "metric.description", &ctx);
                attributes(&mut metric.metadata, "metric.metadata", policy, v, &ctx);
                let mut points = |attrs: &mut Vec<KeyValue>, exemplars: &mut Vec<Exemplar>| {
                    attributes(attrs, "metric.attributes", policy, v, &ctx);
                    for e in exemplars {
                        attributes(
                            &mut e.filtered_attributes,
                            "metric.exemplars.attributes",
                            policy,
                            v,
                            &ctx,
                        );
                    }
                };
                match &mut metric.data {
                    Some(Data::Gauge(g)) => {
                        for p in &mut g.data_points {
                            points(&mut p.attributes, &mut p.exemplars);
                        }
                    }
                    Some(Data::Sum(s)) => {
                        for p in &mut s.data_points {
                            points(&mut p.attributes, &mut p.exemplars);
                        }
                    }
                    Some(Data::Histogram(h)) => {
                        for p in &mut h.data_points {
                            points(&mut p.attributes, &mut p.exemplars);
                        }
                    }
                    Some(Data::ExponentialHistogram(h)) => {
                        for p in &mut h.data_points {
                            points(&mut p.attributes, &mut p.exemplars);
                        }
                    }
                    Some(Data::Summary(s)) => {
                        for p in &mut s.data_points {
                            points(&mut p.attributes, &mut Vec::new());
                        }
                    }
                    None => {}
                }
            }
        }
    }
}

/// The service a resource names, read before anything is redacted.
fn resource_ctx(signal: &'static str, resource: Option<&Resource>) -> Ctx {
    let get = |key: &str| {
        resource
            .into_iter()
            .flat_map(|r| &r.attributes)
            .find(|kv| kv.key == key)
            .and_then(|kv| kv.value.as_ref())
            .and_then(|v| match &v.value {
                Some(Value::StringValue(s)) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    Ctx {
        signal,
        service: get("service.name"),
        instance: get("service.instance.id"),
        ..Ctx::default()
    }
}

fn scope(
    scope: Option<&mut InstrumentationScope>,
    policy: &Policy,
    v: &mut dyn Visitor,
    ctx: &Ctx,
) {
    // A scope's name and version are the instrumentation library's, not the app's data.
    if let Some(s) = scope {
        attributes(&mut s.attributes, "scope.attributes", policy, v, ctx);
    }
}

fn attributes(kvs: &mut [KeyValue], field: &str, policy: &Policy, v: &mut dyn Visitor, ctx: &Ctx) {
    for kv in kvs {
        if policy.skips_key(&kv.key) {
            continue;
        }
        let whole = policy.redacts_key(&kv.key);
        v.key(&mut kv.key, &format!("{field}.key"), ctx);
        // Named after the key as redacted, so a finding never repeats PHI from a key.
        let at = format!("{field}[{}]", kv.key);
        if let Some(value) = &mut kv.value {
            if whole {
                v.sensitive(value, &at, ctx);
            } else {
                any_value(value, &at, policy, v, ctx);
            }
        }
    }
}

fn any_value(value: &mut AnyValue, field: &str, policy: &Policy, v: &mut dyn Visitor, ctx: &Ctx) {
    match &mut value.value {
        Some(Value::StringValue(s)) => v.text(s, field, ctx),
        Some(Value::BytesValue(b)) => {
            // Bytes that are text are scanned as text.
            if let Ok(s) = std::str::from_utf8(b) {
                let mut s = s.to_owned();
                v.text(&mut s, field, ctx);
                *b = s.into_bytes();
            }
        }
        Some(Value::ArrayValue(a)) => {
            let at = format!("{field}[]");
            for item in &mut a.values {
                any_value(item, &at, policy, v, ctx);
            }
        }
        Some(Value::KvlistValue(l)) => attributes(&mut l.values, field, policy, v, ctx),
        // A string table index, used by profiles only, is a number.
        Some(
            Value::BoolValue(_)
            | Value::IntValue(_)
            | Value::DoubleValue(_)
            | Value::StringValueStrindex(_),
        )
        | None => {}
    }
}
