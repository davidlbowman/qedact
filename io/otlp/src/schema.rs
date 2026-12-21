//! The messages of opentelemetry-proto v1 that an export request can hold, and the fields that
//! matter here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Traces,
    Logs,
    Metrics,
}

impl Signal {
    pub fn name(self) -> &'static str {
        match self {
            Signal::Traces => "traces",
            Signal::Logs => "logs",
            Signal::Metrics => "metrics",
        }
    }
}

/// A message type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    TracesRequest,
    LogsRequest,
    MetricsRequest,
    ResourceSpans,
    ResourceLogs,
    ResourceMetrics,
    Resource,
    EntityRef,
    Scope,
    ScopeSpans,
    ScopeLogs,
    ScopeMetrics,
    Span,
    Event,
    Link,
    Status,
    LogRecord,
    Metric,
    Gauge,
    Sum,
    Histogram,
    ExponentialHistogram,
    Summary,
    NumberPoint,
    HistogramPoint,
    ExponentialPoint,
    Buckets,
    SummaryPoint,
    Quantile,
    Exemplar,
    KeyValue,
    AnyValue,
    ArrayValue,
    KeyValueList,
}

/// What a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number with this wire type: 0 varint, 1 fixed 64, 5 fixed 32. Repeated numbers may also
    /// come packed, as one length-delimited field.
    Number(u8),
    /// Text that is scanned, under this name.
    Text(&'static str),
    /// Text that isn't scanned: names of libraries and schemas, and trace state.
    Name,
    Bytes,
    Message(Ty),
    /// An `AnyValue`, scanned under this name.
    Value(&'static str),
}

/// How a field is written in OTLP/JSON, beyond what its [`Kind`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Json {
    /// As its kind says: a string, or a message as an object.
    Plain,
    /// Bytes as hex: trace and span ids, as OTLP's JSON encoding has them.
    Hex,
    /// Other bytes, as base64.
    Base64,
    Int32,
    Uint32,
    /// A zigzag-encoded `sint32`.
    Sint32,
    Int64,
    Uint64,
    Bool,
    Enum(Enum),
    Fixed64,
    Sfixed64,
    Double,
    Fixed32,
}

/// The enums of OTLP, whose values JSON may give by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enum {
    SpanKind,
    StatusCode,
    SeverityNumber,
    AggregationTemporality,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub number: u64,
    pub kind: Kind,
    pub repeated: bool,
    /// The field's name in the .proto, in snake_case. OTLP/JSON uses it in lowerCamelCase.
    pub name: &'static str,
    pub json: Json,
}

const fn one(number: u64, name: &'static str, kind: Kind) -> Field {
    Field { number, kind, repeated: false, name, json: Json::Plain }
}

const fn many(number: u64, name: &'static str, kind: Kind) -> Field {
    Field { number, kind, repeated: true, name, json: Json::Plain }
}

/// The wire type a number of this JSON form takes.
const fn wire_of(json: Json) -> u8 {
    match json {
        Json::Fixed64 | Json::Sfixed64 | Json::Double => 1,
        Json::Fixed32 => 5,
        _ => 0,
    }
}

const fn num(number: u64, name: &'static str, json: Json) -> Field {
    Field { number, kind: Kind::Number(wire_of(json)), repeated: false, name, json }
}

const fn nums(number: u64, name: &'static str, json: Json) -> Field {
    Field { number, kind: Kind::Number(wire_of(json)), repeated: true, name, json }
}

/// A trace or span id.
const fn id(number: u64, name: &'static str) -> Field {
    Field { number, kind: Kind::Bytes, repeated: false, name, json: Json::Hex }
}

use Kind::{Message as M, Name, Text as T};

const U32: Json = Json::Uint32;
const F64: Json = Json::Fixed64;
const DBL: Json = Json::Double;

/// The fields of `ty` that are kept, in the order they are written.
pub fn fields(ty: Ty) -> &'static [Field] {
    match ty {
        Ty::TracesRequest => &TRACES_REQUEST,
        Ty::LogsRequest => &LOGS_REQUEST,
        Ty::MetricsRequest => &METRICS_REQUEST,
        Ty::ResourceSpans => &RESOURCE_SPANS,
        Ty::ResourceLogs => &RESOURCE_LOGS,
        Ty::ResourceMetrics => &RESOURCE_METRICS,
        Ty::Resource => &RESOURCE,
        Ty::EntityRef => &ENTITY_REF,
        Ty::Scope => &SCOPE,
        Ty::ScopeSpans => &SCOPE_SPANS,
        Ty::ScopeLogs => &SCOPE_LOGS,
        Ty::ScopeMetrics => &SCOPE_METRICS,
        Ty::Span => &SPAN,
        Ty::Event => &EVENT,
        Ty::Link => &LINK,
        Ty::Status => &STATUS,
        Ty::LogRecord => &LOG_RECORD,
        Ty::Metric => &METRIC,
        Ty::Gauge => &GAUGE,
        Ty::Sum => &SUM,
        Ty::Histogram => &HISTOGRAM,
        Ty::ExponentialHistogram => &EXPONENTIAL_HISTOGRAM,
        Ty::Summary => &SUMMARY,
        Ty::NumberPoint => &NUMBER_POINT,
        Ty::HistogramPoint => &HISTOGRAM_POINT,
        Ty::ExponentialPoint => &EXPONENTIAL_POINT,
        Ty::Buckets => &BUCKETS,
        Ty::SummaryPoint => &SUMMARY_POINT,
        Ty::Quantile => &QUANTILE,
        Ty::Exemplar => &EXEMPLAR,
        Ty::KeyValue => &KEY_VALUE,
        Ty::AnyValue => &ANY_VALUE,
        Ty::ArrayValue => &ARRAY_VALUE,
        Ty::KeyValueList => &KEY_VALUE_LIST,
    }
}

// KeyValue, AnyValue and their containers are walked by hand, in walk.rs; these list their fields.
static TRACES_REQUEST: [Field; 1] = [many(1, "resource_spans", M(Ty::ResourceSpans))];
static LOGS_REQUEST: [Field; 1] = [many(1, "resource_logs", M(Ty::ResourceLogs))];
static METRICS_REQUEST: [Field; 1] = [many(1, "resource_metrics", M(Ty::ResourceMetrics))];
static RESOURCE_SPANS: [Field; 3] = [one(1, "resource", M(Ty::Resource)), many(2, "scope_spans", M(Ty::ScopeSpans)), one(3, "schema_url", Name)];
static RESOURCE_LOGS: [Field; 3] = [one(1, "resource", M(Ty::Resource)), many(2, "scope_logs", M(Ty::ScopeLogs)), one(3, "schema_url", Name)];
static RESOURCE_METRICS: [Field; 3] = [one(1, "resource", M(Ty::Resource)), many(2, "scope_metrics", M(Ty::ScopeMetrics)), one(3, "schema_url", Name)];
static RESOURCE: [Field; 3] = [many(1, "attributes", M(Ty::KeyValue)), num(2, "dropped_attributes_count", U32), many(3, "entity_refs", M(Ty::EntityRef))];
static ENTITY_REF: [Field; 4] = [one(1, "schema_url", Name), one(2, "type", Name), many(3, "id_keys", Name), many(4, "description_keys", Name)];
static SCOPE: [Field; 4] = [one(1, "name", Name), one(2, "version", Name), many(3, "attributes", M(Ty::KeyValue)), num(4, "dropped_attributes_count", U32)];
static SCOPE_SPANS: [Field; 3] = [one(1, "scope", M(Ty::Scope)), many(2, "spans", M(Ty::Span)), one(3, "schema_url", Name)];
static SCOPE_LOGS: [Field; 3] = [one(1, "scope", M(Ty::Scope)), many(2, "log_records", M(Ty::LogRecord)), one(3, "schema_url", Name)];
static SCOPE_METRICS: [Field; 3] = [one(1, "scope", M(Ty::Scope)), many(2, "metrics", M(Ty::Metric)), one(3, "schema_url", Name)];
static SPAN: [Field; 16] = [id(1, "trace_id"),
            id(2, "span_id"),
            one(3, "trace_state", Name),
            id(4, "parent_span_id"),
            one(5, "name", T("span.name")),
            num(6, "kind", Json::Enum(Enum::SpanKind)),
            num(7, "start_time_unix_nano", F64),
            num(8, "end_time_unix_nano", F64),
            many(9, "attributes", M(Ty::KeyValue)),
            num(10, "dropped_attributes_count", U32),
            many(11, "events", M(Ty::Event)),
            num(12, "dropped_events_count", U32),
            many(13, "links", M(Ty::Link)),
            num(14, "dropped_links_count", U32),
            one(15, "status", M(Ty::Status)),
            num(16, "flags", Json::Fixed32)];
static EVENT: [Field; 4] = [num(1, "time_unix_nano", F64),
            one(2, "name", T("span.events.name")),
            many(3, "attributes", M(Ty::KeyValue)),
            num(4, "dropped_attributes_count", U32)];
static LINK: [Field; 6] = [id(1, "trace_id"),
            id(2, "span_id"),
            one(3, "trace_state", Name),
            many(4, "attributes", M(Ty::KeyValue)),
            num(5, "dropped_attributes_count", U32),
            num(6, "flags", Json::Fixed32)];
static STATUS: [Field; 2] = [one(2, "message", T("span.status.message")), num(3, "code", Json::Enum(Enum::StatusCode))];
static LOG_RECORD: [Field; 11] = [num(1, "time_unix_nano", F64),
            num(2, "severity_number", Json::Enum(Enum::SeverityNumber)),
            one(3, "severity_text", Name),
            one(5, "body", Kind::Value("log.body")),
            many(6, "attributes", M(Ty::KeyValue)),
            num(7, "dropped_attributes_count", U32),
            num(8, "flags", Json::Fixed32),
            id(9, "trace_id"),
            id(10, "span_id"),
            num(11, "observed_time_unix_nano", F64),
            one(12, "event_name", T("log.event_name"))];
static METRIC: [Field; 9] = [one(1, "name", T("metric.name")),
            one(2, "description", T("metric.description")),
            one(3, "unit", Name),
            one(5, "gauge", M(Ty::Gauge)),
            one(7, "sum", M(Ty::Sum)),
            one(9, "histogram", M(Ty::Histogram)),
            one(10, "exponential_histogram", M(Ty::ExponentialHistogram)),
            one(11, "summary", M(Ty::Summary)),
            many(12, "metadata", M(Ty::KeyValue))];
static GAUGE: [Field; 1] = [many(1, "data_points", M(Ty::NumberPoint))];
static SUM: [Field; 3] = [many(1, "data_points", M(Ty::NumberPoint)),
            num(2, "aggregation_temporality", Json::Enum(Enum::AggregationTemporality)),
            num(3, "is_monotonic", Json::Bool)];
static HISTOGRAM: [Field; 2] = [many(1, "data_points", M(Ty::HistogramPoint)), num(2, "aggregation_temporality", Json::Enum(Enum::AggregationTemporality))];
static EXPONENTIAL_HISTOGRAM: [Field; 2] = [many(1, "data_points", M(Ty::ExponentialPoint)), num(2, "aggregation_temporality", Json::Enum(Enum::AggregationTemporality))];
static SUMMARY: [Field; 1] = [many(1, "data_points", M(Ty::SummaryPoint))];
static NUMBER_POINT: [Field; 7] = [many(7, "attributes", M(Ty::KeyValue)),
            num(2, "start_time_unix_nano", F64),
            num(3, "time_unix_nano", F64),
            num(4, "as_double", DBL),
            num(6, "as_int", Json::Sfixed64),
            many(5, "exemplars", M(Ty::Exemplar)),
            num(8, "flags", U32)];
static HISTOGRAM_POINT: [Field; 11] = [many(9, "attributes", M(Ty::KeyValue)),
            num(2, "start_time_unix_nano", F64),
            num(3, "time_unix_nano", F64),
            num(4, "count", F64),
            num(5, "sum", DBL),
            nums(6, "bucket_counts", F64),
            nums(7, "explicit_bounds", DBL),
            many(8, "exemplars", M(Ty::Exemplar)),
            num(10, "flags", U32),
            num(11, "min", DBL),
            num(12, "max", DBL)];
static EXPONENTIAL_POINT: [Field; 14] = [many(1, "attributes", M(Ty::KeyValue)),
            num(2, "start_time_unix_nano", F64),
            num(3, "time_unix_nano", F64),
            num(4, "count", F64),
            num(5, "sum", DBL),
            num(6, "scale", Json::Sint32),
            num(7, "zero_count", F64),
            one(8, "positive", M(Ty::Buckets)),
            one(9, "negative", M(Ty::Buckets)),
            num(10, "flags", U32),
            many(11, "exemplars", M(Ty::Exemplar)),
            num(12, "min", DBL),
            num(13, "max", DBL),
            num(14, "zero_threshold", DBL)];
static BUCKETS: [Field; 2] = [num(1, "offset", Json::Sint32), nums(2, "bucket_counts", Json::Uint64)];
static SUMMARY_POINT: [Field; 7] = [many(7, "attributes", M(Ty::KeyValue)),
            num(2, "start_time_unix_nano", F64),
            num(3, "time_unix_nano", F64),
            num(4, "count", F64),
            num(5, "sum", DBL),
            many(6, "quantile_values", M(Ty::Quantile)),
            num(8, "flags", U32)];
static QUANTILE: [Field; 2] = [num(1, "quantile", DBL), num(2, "value", DBL)];
static EXEMPLAR: [Field; 6] = [many(7, "filtered_attributes", M(Ty::KeyValue)),
            num(2, "time_unix_nano", F64),
            num(3, "as_double", DBL),
            num(6, "as_int", Json::Sfixed64),
            id(4, "span_id"),
            id(5, "trace_id")];
static KEY_VALUE: [Field; 2] = [one(1, "key", Name), one(2, "value", M(Ty::AnyValue))];
static ANY_VALUE: [Field; 0] = [];
static ARRAY_VALUE: [Field; 1] = [many(1, "values", M(Ty::AnyValue))];
static KEY_VALUE_LIST: [Field; 1] = [many(1, "values", M(Ty::KeyValue))];

/// Where a message's attributes sit, for naming the fields they're found in.
pub fn attributes_name(ty: Ty) -> &'static str {
    match ty {
        Ty::Resource => "resource.attributes",
        Ty::Scope => "scope.attributes",
        Ty::Span => "span.attributes",
        Ty::Event => "span.events.attributes",
        Ty::Link => "span.links.attributes",
        Ty::LogRecord => "log.attributes",
        Ty::Metric => "metric.metadata",
        Ty::Exemplar => "metric.exemplars.attributes",
        _ => "metric.attributes",
    }
}
