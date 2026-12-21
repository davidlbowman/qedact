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

    pub(crate) fn request_type(self) -> MessageType {
        match self {
            Signal::Traces => MessageType::TracesRequest,
            Signal::Logs => MessageType::LogsRequest,
            Signal::Metrics => MessageType::MetricsRequest,
        }
    }
}

pub(crate) mod wire_type {
    pub const VARINT: u8 = 0;
    pub const FIXED64: u8 = 1;
    pub const LENGTH_DELIMITED: u8 = 2;
    pub const FIXED32: u8 = 5;
}

pub(crate) mod field_number {
    pub const RESOURCE: u64 = 1;
    pub const SPAN_TRACE_ID: u64 = 1;
    pub const SPAN_SPAN_ID: u64 = 2;
    pub const SPAN_ATTRIBUTES: u64 = 9;
    pub const LOG_ATTRIBUTES: u64 = 6;
    pub const LOG_TRACE_ID: u64 = 9;
    pub const LOG_SPAN_ID: u64 = 10;
    pub const RESOURCE_ATTRIBUTES: u64 = 1;
    pub const KEY: u64 = 1;
    pub const VALUE: u64 = 2;
    pub const LIST_VALUES: u64 = 1;
    pub const PARTIAL_SUCCESS: u64 = 1;
    pub const REJECTED_COUNT: u64 = 1;
    pub const ERROR_MESSAGE: u64 = 2;
}

pub(crate) mod any_value {
    pub const STRING: u64 = 1;
    pub const BOOL: u64 = 2;
    pub const INT: u64 = 3;
    pub const DOUBLE: u64 = 4;
    pub const ARRAY: u64 = 5;
    pub const KEY_VALUE_LIST: u64 = 6;
    pub const BYTES: u64 = 7;
    pub const STRING_INDEX: u64 = 8;
    pub const NAMES: [&str; 7] = ["string_value", "bool_value", "int_value", "double_value", "array_value", "kvlist_value", "bytes_value"];

    pub fn wire_type_of(member: u64) -> Option<u8> {
        use super::wire_type::*;
        match member {
            STRING | ARRAY | KEY_VALUE_LIST | BYTES => Some(LENGTH_DELIMITED),
            BOOL | INT | STRING_INDEX => Some(VARINT),
            DOUBLE => Some(FIXED64),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageType {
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

impl MessageType {
    pub(crate) fn sets_resource_context(self) -> bool {
        matches!(self, MessageType::ResourceSpans | MessageType::ResourceLogs | MessageType::ResourceMetrics)
    }

    pub(crate) fn sets_record_context(self) -> bool {
        matches!(self, MessageType::Span | MessageType::LogRecord)
    }

    pub(crate) fn attributes_field_name(self) -> &'static str {
        match self {
            MessageType::Resource => "resource.attributes",
            MessageType::Scope => "scope.attributes",
            MessageType::Span => "span.attributes",
            MessageType::Event => "span.events.attributes",
            MessageType::Link => "span.links.attributes",
            MessageType::LogRecord => "log.attributes",
            MessageType::Metric => "metric.metadata",
            MessageType::Exemplar => "metric.exemplars.attributes",
            _ => "metric.attributes",
        }
    }

    pub(crate) fn fields(self) -> &'static [Field] {
        match self {
            MessageType::TracesRequest => &TRACES_REQUEST,
            MessageType::LogsRequest => &LOGS_REQUEST,
            MessageType::MetricsRequest => &METRICS_REQUEST,
            MessageType::ResourceSpans => &RESOURCE_SPANS,
            MessageType::ResourceLogs => &RESOURCE_LOGS,
            MessageType::ResourceMetrics => &RESOURCE_METRICS,
            MessageType::Resource => &RESOURCE,
            MessageType::EntityRef => &ENTITY_REF,
            MessageType::Scope => &SCOPE,
            MessageType::ScopeSpans => &SCOPE_SPANS,
            MessageType::ScopeLogs => &SCOPE_LOGS,
            MessageType::ScopeMetrics => &SCOPE_METRICS,
            MessageType::Span => &SPAN,
            MessageType::Event => &EVENT,
            MessageType::Link => &LINK,
            MessageType::Status => &STATUS,
            MessageType::LogRecord => &LOG_RECORD,
            MessageType::Metric => &METRIC,
            MessageType::Gauge => &GAUGE,
            MessageType::Sum => &SUM,
            MessageType::Histogram => &HISTOGRAM,
            MessageType::ExponentialHistogram => &EXPONENTIAL_HISTOGRAM,
            MessageType::Summary => &SUMMARY,
            MessageType::NumberPoint => &NUMBER_POINT,
            MessageType::HistogramPoint => &HISTOGRAM_POINT,
            MessageType::ExponentialPoint => &EXPONENTIAL_POINT,
            MessageType::Buckets => &BUCKETS,
            MessageType::SummaryPoint => &SUMMARY_POINT,
            MessageType::Quantile => &QUANTILE,
            MessageType::Exemplar => &EXEMPLAR,
            MessageType::KeyValue => &KEY_VALUE,
            MessageType::AnyValue => &ANY_VALUE,
            MessageType::ArrayValue => &ARRAY_VALUE,
            MessageType::KeyValueList => &KEY_VALUE_LIST,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Number(u8),
    ScannedText(&'static str),
    UnscannedName,
    Bytes,
    Message(MessageType),
    ScannedAnyValue(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonForm {
    AsKind,
    HexBytes,
    Uint32,
    Sint32,
    Int64,
    Uint64,
    Bool,
    Enum(EnumType),
    Fixed64,
    Sfixed64,
    Double,
    Fixed32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnumType {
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
    pub proto_name: &'static str,
    pub json: JsonForm,
}

const fn singular(number: u64, proto_name: &'static str, kind: Kind) -> Field {
    Field { number, kind, repeated: false, proto_name, json: JsonForm::AsKind }
}

const fn repeated(number: u64, proto_name: &'static str, kind: Kind) -> Field {
    Field { number, kind, repeated: true, proto_name, json: JsonForm::AsKind }
}

const fn wire_type_of(json: JsonForm) -> u8 {
    match json {
        JsonForm::Fixed64 | JsonForm::Sfixed64 | JsonForm::Double => wire_type::FIXED64,
        JsonForm::Fixed32 => wire_type::FIXED32,
        _ => wire_type::VARINT,
    }
}

const fn number(number: u64, proto_name: &'static str, json: JsonForm) -> Field {
    Field { number, kind: Kind::Number(wire_type_of(json)), repeated: false, proto_name, json }
}

const fn numbers(number: u64, proto_name: &'static str, json: JsonForm) -> Field {
    Field { number, kind: Kind::Number(wire_type_of(json)), repeated: true, proto_name, json }
}

const fn id(number: u64, proto_name: &'static str) -> Field {
    Field { number, kind: Kind::Bytes, repeated: false, proto_name, json: JsonForm::HexBytes }
}

const fn message(message_type: MessageType) -> Kind {
    Kind::Message(message_type)
}

const NAME: Kind = Kind::UnscannedName;
const ATTRIBUTES: Kind = Kind::Message(MessageType::KeyValue);
const COUNT: JsonForm = JsonForm::Uint32;
const NANOSECONDS: JsonForm = JsonForm::Fixed64;
const FIXED_COUNT: JsonForm = JsonForm::Fixed64;
const DOUBLE: JsonForm = JsonForm::Double;
const FLAGS: JsonForm = JsonForm::Fixed32;
const POINT_FLAGS: JsonForm = JsonForm::Uint32;
const AS_INT: JsonForm = JsonForm::Sfixed64;
const TEMPORALITY: JsonForm = JsonForm::Enum(EnumType::AggregationTemporality);

static TRACES_REQUEST: [Field; 1] = [repeated(1, "resource_spans", message(MessageType::ResourceSpans))];
static LOGS_REQUEST: [Field; 1] = [repeated(1, "resource_logs", message(MessageType::ResourceLogs))];
static METRICS_REQUEST: [Field; 1] = [repeated(1, "resource_metrics", message(MessageType::ResourceMetrics))];
static RESOURCE_SPANS: [Field; 3] = [
    singular(1, "resource", message(MessageType::Resource)),
    repeated(2, "scope_spans", message(MessageType::ScopeSpans)),
    singular(3, "schema_url", NAME),
];
static RESOURCE_LOGS: [Field; 3] = [
    singular(1, "resource", message(MessageType::Resource)),
    repeated(2, "scope_logs", message(MessageType::ScopeLogs)),
    singular(3, "schema_url", NAME),
];
static RESOURCE_METRICS: [Field; 3] = [
    singular(1, "resource", message(MessageType::Resource)),
    repeated(2, "scope_metrics", message(MessageType::ScopeMetrics)),
    singular(3, "schema_url", NAME),
];
static RESOURCE: [Field; 3] = [
    repeated(1, "attributes", ATTRIBUTES),
    number(2, "dropped_attributes_count", COUNT),
    repeated(3, "entity_refs", message(MessageType::EntityRef)),
];
static ENTITY_REF: [Field; 4] = [
    singular(1, "schema_url", NAME),
    singular(2, "type", NAME),
    repeated(3, "id_keys", NAME),
    repeated(4, "description_keys", NAME),
];
static SCOPE: [Field; 4] = [
    singular(1, "name", NAME),
    singular(2, "version", NAME),
    repeated(3, "attributes", ATTRIBUTES),
    number(4, "dropped_attributes_count", COUNT),
];
static SCOPE_SPANS: [Field; 3] = [
    singular(1, "scope", message(MessageType::Scope)),
    repeated(2, "spans", message(MessageType::Span)),
    singular(3, "schema_url", NAME),
];
static SCOPE_LOGS: [Field; 3] = [
    singular(1, "scope", message(MessageType::Scope)),
    repeated(2, "log_records", message(MessageType::LogRecord)),
    singular(3, "schema_url", NAME),
];
static SCOPE_METRICS: [Field; 3] = [
    singular(1, "scope", message(MessageType::Scope)),
    repeated(2, "metrics", message(MessageType::Metric)),
    singular(3, "schema_url", NAME),
];
static SPAN: [Field; 16] = [
    id(1, "trace_id"),
    id(2, "span_id"),
    singular(3, "trace_state", NAME),
    id(4, "parent_span_id"),
    singular(5, "name", Kind::ScannedText("span.name")),
    number(6, "kind", JsonForm::Enum(EnumType::SpanKind)),
    number(7, "start_time_unix_nano", NANOSECONDS),
    number(8, "end_time_unix_nano", NANOSECONDS),
    repeated(9, "attributes", ATTRIBUTES),
    number(10, "dropped_attributes_count", COUNT),
    repeated(11, "events", message(MessageType::Event)),
    number(12, "dropped_events_count", COUNT),
    repeated(13, "links", message(MessageType::Link)),
    number(14, "dropped_links_count", COUNT),
    singular(15, "status", message(MessageType::Status)),
    number(16, "flags", FLAGS),
];
static EVENT: [Field; 4] = [
    number(1, "time_unix_nano", NANOSECONDS),
    singular(2, "name", Kind::ScannedText("span.events.name")),
    repeated(3, "attributes", ATTRIBUTES),
    number(4, "dropped_attributes_count", COUNT),
];
static LINK: [Field; 6] = [
    id(1, "trace_id"),
    id(2, "span_id"),
    singular(3, "trace_state", NAME),
    repeated(4, "attributes", ATTRIBUTES),
    number(5, "dropped_attributes_count", COUNT),
    number(6, "flags", FLAGS),
];
static STATUS: [Field; 2] = [
    singular(2, "message", Kind::ScannedText("span.status.message")),
    number(3, "code", JsonForm::Enum(EnumType::StatusCode)),
];
static LOG_RECORD: [Field; 11] = [
    number(1, "time_unix_nano", NANOSECONDS),
    number(2, "severity_number", JsonForm::Enum(EnumType::SeverityNumber)),
    singular(3, "severity_text", NAME),
    singular(5, "body", Kind::ScannedAnyValue("log.body")),
    repeated(6, "attributes", ATTRIBUTES),
    number(7, "dropped_attributes_count", COUNT),
    number(8, "flags", FLAGS),
    id(9, "trace_id"),
    id(10, "span_id"),
    number(11, "observed_time_unix_nano", NANOSECONDS),
    singular(12, "event_name", Kind::ScannedText("log.event_name")),
];
static METRIC: [Field; 9] = [
    singular(1, "name", Kind::ScannedText("metric.name")),
    singular(2, "description", Kind::ScannedText("metric.description")),
    singular(3, "unit", NAME),
    singular(5, "gauge", message(MessageType::Gauge)),
    singular(7, "sum", message(MessageType::Sum)),
    singular(9, "histogram", message(MessageType::Histogram)),
    singular(10, "exponential_histogram", message(MessageType::ExponentialHistogram)),
    singular(11, "summary", message(MessageType::Summary)),
    repeated(12, "metadata", ATTRIBUTES),
];
static GAUGE: [Field; 1] = [repeated(1, "data_points", message(MessageType::NumberPoint))];
static SUM: [Field; 3] = [
    repeated(1, "data_points", message(MessageType::NumberPoint)),
    number(2, "aggregation_temporality", TEMPORALITY),
    number(3, "is_monotonic", JsonForm::Bool),
];
static HISTOGRAM: [Field; 2] = [repeated(1, "data_points", message(MessageType::HistogramPoint)), number(2, "aggregation_temporality", TEMPORALITY)];
static EXPONENTIAL_HISTOGRAM: [Field; 2] = [
    repeated(1, "data_points", message(MessageType::ExponentialPoint)),
    number(2, "aggregation_temporality", TEMPORALITY),
];
static SUMMARY: [Field; 1] = [repeated(1, "data_points", message(MessageType::SummaryPoint))];
static NUMBER_POINT: [Field; 7] = [
    repeated(7, "attributes", ATTRIBUTES),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "as_double", DOUBLE),
    number(6, "as_int", AS_INT),
    repeated(5, "exemplars", message(MessageType::Exemplar)),
    number(8, "flags", POINT_FLAGS),
];
static HISTOGRAM_POINT: [Field; 11] = [
    repeated(9, "attributes", ATTRIBUTES),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    numbers(6, "bucket_counts", FIXED_COUNT),
    numbers(7, "explicit_bounds", DOUBLE),
    repeated(8, "exemplars", message(MessageType::Exemplar)),
    number(10, "flags", POINT_FLAGS),
    number(11, "min", DOUBLE),
    number(12, "max", DOUBLE),
];
static EXPONENTIAL_POINT: [Field; 14] = [
    repeated(1, "attributes", ATTRIBUTES),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    number(6, "scale", JsonForm::Sint32),
    number(7, "zero_count", FIXED_COUNT),
    singular(8, "positive", message(MessageType::Buckets)),
    singular(9, "negative", message(MessageType::Buckets)),
    number(10, "flags", POINT_FLAGS),
    repeated(11, "exemplars", message(MessageType::Exemplar)),
    number(12, "min", DOUBLE),
    number(13, "max", DOUBLE),
    number(14, "zero_threshold", DOUBLE),
];
static BUCKETS: [Field; 2] = [number(1, "offset", JsonForm::Sint32), numbers(2, "bucket_counts", JsonForm::Uint64)];
static SUMMARY_POINT: [Field; 7] = [
    repeated(7, "attributes", ATTRIBUTES),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    repeated(6, "quantile_values", message(MessageType::Quantile)),
    number(8, "flags", POINT_FLAGS),
];
static QUANTILE: [Field; 2] = [number(1, "quantile", DOUBLE), number(2, "value", DOUBLE)];
static EXEMPLAR: [Field; 6] = [
    repeated(7, "filtered_attributes", ATTRIBUTES),
    number(2, "time_unix_nano", NANOSECONDS),
    number(3, "as_double", DOUBLE),
    number(6, "as_int", AS_INT),
    id(4, "span_id"),
    id(5, "trace_id"),
];
static KEY_VALUE: [Field; 2] = [singular(1, "key", NAME), singular(2, "value", message(MessageType::AnyValue))];
static ANY_VALUE: [Field; 0] = [];
static ARRAY_VALUE: [Field; 1] = [repeated(1, "values", message(MessageType::AnyValue))];
static KEY_VALUE_LIST: [Field; 1] = [repeated(1, "values", ATTRIBUTES)];
