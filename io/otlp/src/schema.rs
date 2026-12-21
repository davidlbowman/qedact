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

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub number: u64,
    pub kind: Kind,
    pub repeated: bool,
}

const fn one(number: u64, kind: Kind) -> Field {
    Field { number, kind, repeated: false }
}

const fn many(number: u64, kind: Kind) -> Field {
    Field { number, kind, repeated: true }
}

use Kind::{Bytes, Message as M, Name, Number as N, Text as T};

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
static TRACES_REQUEST: [Field; 1] = [many(1, M(Ty::ResourceSpans))];
static LOGS_REQUEST: [Field; 1] = [many(1, M(Ty::ResourceLogs))];
static METRICS_REQUEST: [Field; 1] = [many(1, M(Ty::ResourceMetrics))];
static RESOURCE_SPANS: [Field; 3] = [one(1, M(Ty::Resource)), many(2, M(Ty::ScopeSpans)), one(3, Name)];
static RESOURCE_LOGS: [Field; 3] = [one(1, M(Ty::Resource)), many(2, M(Ty::ScopeLogs)), one(3, Name)];
static RESOURCE_METRICS: [Field; 3] = [one(1, M(Ty::Resource)), many(2, M(Ty::ScopeMetrics)), one(3, Name)];
static RESOURCE: [Field; 3] = [many(1, M(Ty::KeyValue)), one(2, N(0)), many(3, M(Ty::EntityRef))];
static ENTITY_REF: [Field; 4] = [one(1, Name), one(2, Name), many(3, Name), many(4, Name)];
static SCOPE: [Field; 4] = [one(1, Name), one(2, Name), many(3, M(Ty::KeyValue)), one(4, N(0))];
static SCOPE_SPANS: [Field; 3] = [one(1, M(Ty::Scope)), many(2, M(Ty::Span)), one(3, Name)];
static SCOPE_LOGS: [Field; 3] = [one(1, M(Ty::Scope)), many(2, M(Ty::LogRecord)), one(3, Name)];
static SCOPE_METRICS: [Field; 3] = [one(1, M(Ty::Scope)), many(2, M(Ty::Metric)), one(3, Name)];
static SPAN: [Field; 16] = [one(1, Bytes),
            one(2, Bytes),
            one(3, Name),
            one(4, Bytes),
            one(5, T("span.name")),
            one(6, N(0)),
            one(7, N(1)),
            one(8, N(1)),
            many(9, M(Ty::KeyValue)),
            one(10, N(0)),
            many(11, M(Ty::Event)),
            one(12, N(0)),
            many(13, M(Ty::Link)),
            one(14, N(0)),
            one(15, M(Ty::Status)),
            one(16, N(5))];
static EVENT: [Field; 4] = [one(1, N(1)), one(2, T("span.events.name")), many(3, M(Ty::KeyValue)), one(4, N(0))];
static LINK: [Field; 6] = [one(1, Bytes), one(2, Bytes), one(3, Name), many(4, M(Ty::KeyValue)), one(5, N(0)), one(6, N(5))];
static STATUS: [Field; 2] = [one(2, T("span.status.message")), one(3, N(0))];
static LOG_RECORD: [Field; 11] = [one(1, N(1)),
            one(2, N(0)),
            one(3, Name),
            one(5, Kind::Value("log.body")),
            many(6, M(Ty::KeyValue)),
            one(7, N(0)),
            one(8, N(5)),
            one(9, Bytes),
            one(10, Bytes),
            one(11, N(1)),
            one(12, T("log.event_name"))];
static METRIC: [Field; 9] = [one(1, T("metric.name")),
            one(2, T("metric.description")),
            one(3, Name),
            one(5, M(Ty::Gauge)),
            one(7, M(Ty::Sum)),
            one(9, M(Ty::Histogram)),
            one(10, M(Ty::ExponentialHistogram)),
            one(11, M(Ty::Summary)),
            many(12, M(Ty::KeyValue))];
static GAUGE: [Field; 1] = [many(1, M(Ty::NumberPoint))];
static SUM: [Field; 3] = [many(1, M(Ty::NumberPoint)), one(2, N(0)), one(3, N(0))];
static HISTOGRAM: [Field; 2] = [many(1, M(Ty::HistogramPoint)), one(2, N(0))];
static EXPONENTIAL_HISTOGRAM: [Field; 2] = [many(1, M(Ty::ExponentialPoint)), one(2, N(0))];
static SUMMARY: [Field; 1] = [many(1, M(Ty::SummaryPoint))];
static NUMBER_POINT: [Field; 7] = [many(7, M(Ty::KeyValue)),
            one(2, N(1)),
            one(3, N(1)),
            one(4, N(1)),
            one(6, N(1)),
            many(5, M(Ty::Exemplar)),
            one(8, N(0))];
static HISTOGRAM_POINT: [Field; 11] = [many(9, M(Ty::KeyValue)),
            one(2, N(1)),
            one(3, N(1)),
            one(4, N(1)),
            one(5, N(1)),
            many(6, N(1)),
            many(7, N(1)),
            many(8, M(Ty::Exemplar)),
            one(10, N(0)),
            one(11, N(1)),
            one(12, N(1))];
static EXPONENTIAL_POINT: [Field; 14] = [many(1, M(Ty::KeyValue)),
            one(2, N(1)),
            one(3, N(1)),
            one(4, N(1)),
            one(5, N(1)),
            one(6, N(0)),
            one(7, N(1)),
            one(8, M(Ty::Buckets)),
            one(9, M(Ty::Buckets)),
            one(10, N(0)),
            many(11, M(Ty::Exemplar)),
            one(12, N(1)),
            one(13, N(1)),
            one(14, N(1))];
static BUCKETS: [Field; 2] = [one(1, N(0)), many(2, N(0))];
static SUMMARY_POINT: [Field; 7] = [many(7, M(Ty::KeyValue)),
            one(2, N(1)),
            one(3, N(1)),
            one(4, N(1)),
            one(5, N(1)),
            many(6, M(Ty::Quantile)),
            one(8, N(0))];
static QUANTILE: [Field; 2] = [one(1, N(1)), one(2, N(1))];
static EXEMPLAR: [Field; 6] = [many(7, M(Ty::KeyValue)), one(2, N(1)), one(3, N(1)), one(6, N(1)), one(4, Bytes), one(5, Bytes)];
static KEY_VALUE: [Field; 2] = [one(1, Name), one(2, M(Ty::AnyValue))];
static ANY_VALUE: [Field; 0] = [];
static ARRAY_VALUE: [Field; 1] = [many(1, M(Ty::AnyValue))];
static KEY_VALUE_LIST: [Field; 1] = [many(1, M(Ty::KeyValue))];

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
