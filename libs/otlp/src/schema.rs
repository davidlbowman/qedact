use otlp_walk::MessageType;

const TRACES_GRPC_PATH: &str = "/opentelemetry.proto.collector.trace.v1.TraceService/Export";
const LOGS_GRPC_PATH: &str = "/opentelemetry.proto.collector.logs.v1.LogsService/Export";
const METRICS_GRPC_PATH: &str = "/opentelemetry.proto.collector.metrics.v1.MetricsService/Export";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Traces,
    Logs,
    Metrics,
}

impl Signal {
    pub const ALL: [Signal; 3] = [Signal::Traces, Signal::Logs, Signal::Metrics];
    pub const GRPC_PATHS: [&'static str; 3] = [TRACES_GRPC_PATH, LOGS_GRPC_PATH, METRICS_GRPC_PATH];

    pub fn name(self) -> &'static str {
        match self {
            Signal::Traces => "traces",
            Signal::Logs => "logs",
            Signal::Metrics => "metrics",
        }
    }

    pub fn from_http_path(path: &str) -> Option<Signal> {
        Signal::ALL.into_iter().find(|signal| signal.http_path() == path)
    }

    pub fn http_path(self) -> &'static str {
        match self {
            Signal::Traces => "/v1/traces",
            Signal::Logs => "/v1/logs",
            Signal::Metrics => "/v1/metrics",
        }
    }

    pub fn from_grpc_path(path: &str) -> Option<Signal> {
        Signal::ALL.into_iter().find(|signal| signal.grpc_path() == path)
    }

    pub fn grpc_path(self) -> &'static str {
        match self {
            Signal::Traces => TRACES_GRPC_PATH,
            Signal::Logs => LOGS_GRPC_PATH,
            Signal::Metrics => METRICS_GRPC_PATH,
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
pub struct JsonField {
    pub number: u64,
    pub proto_name: &'static str,
    pub json: JsonForm,
}

const fn as_kind(number: u64, proto_name: &'static str) -> JsonField {
    JsonField { number, proto_name, json: JsonForm::AsKind }
}

const fn number(number: u64, proto_name: &'static str, json: JsonForm) -> JsonField {
    JsonField { number, proto_name, json }
}

const fn id(number: u64, proto_name: &'static str) -> JsonField {
    JsonField { number, proto_name, json: JsonForm::HexBytes }
}

pub(crate) fn json_fields(message_type: MessageType) -> &'static [JsonField] {
    match message_type {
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
        MessageType::KeyValue => &[],
    }
}

const COUNT: JsonForm = JsonForm::Uint32;
const NANOSECONDS: JsonForm = JsonForm::Fixed64;
const FIXED_COUNT: JsonForm = JsonForm::Fixed64;
const DOUBLE: JsonForm = JsonForm::Double;
const FLAGS: JsonForm = JsonForm::Fixed32;
const POINT_FLAGS: JsonForm = JsonForm::Uint32;
const AS_INT: JsonForm = JsonForm::Sfixed64;
const TEMPORALITY: JsonForm = JsonForm::Enum(EnumType::AggregationTemporality);

static TRACES_REQUEST: [JsonField; 1] = [as_kind(1, "resource_spans")];
static LOGS_REQUEST: [JsonField; 1] = [as_kind(1, "resource_logs")];
static METRICS_REQUEST: [JsonField; 1] = [as_kind(1, "resource_metrics")];
static RESOURCE_SPANS: [JsonField; 3] = [
    as_kind(1, "resource"),
    as_kind(2, "scope_spans"),
    as_kind(3, "schema_url"),
];
static RESOURCE_LOGS: [JsonField; 3] = [
    as_kind(1, "resource"),
    as_kind(2, "scope_logs"),
    as_kind(3, "schema_url"),
];
static RESOURCE_METRICS: [JsonField; 3] = [
    as_kind(1, "resource"),
    as_kind(2, "scope_metrics"),
    as_kind(3, "schema_url"),
];
static RESOURCE: [JsonField; 3] = [
    as_kind(1, "attributes"),
    number(2, "dropped_attributes_count", COUNT),
    as_kind(3, "entity_refs"),
];
static ENTITY_REF: [JsonField; 4] = [
    as_kind(1, "schema_url"),
    as_kind(2, "type"),
    as_kind(3, "id_keys"),
    as_kind(4, "description_keys"),
];
static SCOPE: [JsonField; 4] = [
    as_kind(1, "name"),
    as_kind(2, "version"),
    as_kind(3, "attributes"),
    number(4, "dropped_attributes_count", COUNT),
];
static SCOPE_SPANS: [JsonField; 3] = [
    as_kind(1, "scope"),
    as_kind(2, "spans"),
    as_kind(3, "schema_url"),
];
static SCOPE_LOGS: [JsonField; 3] = [
    as_kind(1, "scope"),
    as_kind(2, "log_records"),
    as_kind(3, "schema_url"),
];
static SCOPE_METRICS: [JsonField; 3] = [
    as_kind(1, "scope"),
    as_kind(2, "metrics"),
    as_kind(3, "schema_url"),
];
static SPAN: [JsonField; 16] = [
    id(1, "trace_id"),
    id(2, "span_id"),
    as_kind(3, "trace_state"),
    id(4, "parent_span_id"),
    as_kind(5, "name"),
    number(6, "kind", JsonForm::Enum(EnumType::SpanKind)),
    number(7, "start_time_unix_nano", NANOSECONDS),
    number(8, "end_time_unix_nano", NANOSECONDS),
    as_kind(9, "attributes"),
    number(10, "dropped_attributes_count", COUNT),
    as_kind(11, "events"),
    number(12, "dropped_events_count", COUNT),
    as_kind(13, "links"),
    number(14, "dropped_links_count", COUNT),
    as_kind(15, "status"),
    number(16, "flags", FLAGS),
];
static EVENT: [JsonField; 4] = [
    number(1, "time_unix_nano", NANOSECONDS),
    as_kind(2, "name"),
    as_kind(3, "attributes"),
    number(4, "dropped_attributes_count", COUNT),
];
static LINK: [JsonField; 6] = [
    id(1, "trace_id"),
    id(2, "span_id"),
    as_kind(3, "trace_state"),
    as_kind(4, "attributes"),
    number(5, "dropped_attributes_count", COUNT),
    number(6, "flags", FLAGS),
];
static STATUS: [JsonField; 2] = [
    as_kind(2, "message"),
    number(3, "code", JsonForm::Enum(EnumType::StatusCode)),
];
static LOG_RECORD: [JsonField; 11] = [
    number(1, "time_unix_nano", NANOSECONDS),
    number(2, "severity_number", JsonForm::Enum(EnumType::SeverityNumber)),
    as_kind(3, "severity_text"),
    as_kind(5, "body"),
    as_kind(6, "attributes"),
    number(7, "dropped_attributes_count", COUNT),
    number(8, "flags", FLAGS),
    id(9, "trace_id"),
    id(10, "span_id"),
    number(11, "observed_time_unix_nano", NANOSECONDS),
    as_kind(12, "event_name"),
];
static METRIC: [JsonField; 9] = [
    as_kind(1, "name"),
    as_kind(2, "description"),
    as_kind(3, "unit"),
    as_kind(5, "gauge"),
    as_kind(7, "sum"),
    as_kind(9, "histogram"),
    as_kind(10, "exponential_histogram"),
    as_kind(11, "summary"),
    as_kind(12, "metadata"),
];
static GAUGE: [JsonField; 1] = [as_kind(1, "data_points")];
static SUM: [JsonField; 3] = [
    as_kind(1, "data_points"),
    number(2, "aggregation_temporality", TEMPORALITY),
    number(3, "is_monotonic", JsonForm::Bool),
];
static HISTOGRAM: [JsonField; 2] = [as_kind(1, "data_points"), number(2, "aggregation_temporality", TEMPORALITY)];
static EXPONENTIAL_HISTOGRAM: [JsonField; 2] = [
    as_kind(1, "data_points"),
    number(2, "aggregation_temporality", TEMPORALITY),
];
static SUMMARY: [JsonField; 1] = [as_kind(1, "data_points")];
static NUMBER_POINT: [JsonField; 7] = [
    as_kind(7, "attributes"),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "as_double", DOUBLE),
    number(6, "as_int", AS_INT),
    as_kind(5, "exemplars"),
    number(8, "flags", POINT_FLAGS),
];
static HISTOGRAM_POINT: [JsonField; 11] = [
    as_kind(9, "attributes"),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    number(6, "bucket_counts", FIXED_COUNT),
    number(7, "explicit_bounds", DOUBLE),
    as_kind(8, "exemplars"),
    number(10, "flags", POINT_FLAGS),
    number(11, "min", DOUBLE),
    number(12, "max", DOUBLE),
];
static EXPONENTIAL_POINT: [JsonField; 14] = [
    as_kind(1, "attributes"),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    number(6, "scale", JsonForm::Sint32),
    number(7, "zero_count", FIXED_COUNT),
    as_kind(8, "positive"),
    as_kind(9, "negative"),
    number(10, "flags", POINT_FLAGS),
    as_kind(11, "exemplars"),
    number(12, "min", DOUBLE),
    number(13, "max", DOUBLE),
    number(14, "zero_threshold", DOUBLE),
];
static BUCKETS: [JsonField; 2] = [number(1, "offset", JsonForm::Sint32), number(2, "bucket_counts", JsonForm::Uint64)];
static SUMMARY_POINT: [JsonField; 7] = [
    as_kind(7, "attributes"),
    number(2, "start_time_unix_nano", NANOSECONDS),
    number(3, "time_unix_nano", NANOSECONDS),
    number(4, "count", FIXED_COUNT),
    number(5, "sum", DOUBLE),
    as_kind(6, "quantile_values"),
    number(8, "flags", POINT_FLAGS),
];
static QUANTILE: [JsonField; 2] = [number(1, "quantile", DOUBLE), number(2, "value", DOUBLE)];
static EXEMPLAR: [JsonField; 6] = [
    as_kind(7, "filtered_attributes"),
    number(2, "time_unix_nano", NANOSECONDS),
    number(3, "as_double", DOUBLE),
    number(6, "as_int", AS_INT),
    id(4, "span_id"),
    id(5, "trace_id"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use otlp_walk::{fields, Kind};

    const MESSAGE_TYPES: [MessageType; 31] = [
        MessageType::TracesRequest,
        MessageType::LogsRequest,
        MessageType::MetricsRequest,
        MessageType::ResourceSpans,
        MessageType::ResourceLogs,
        MessageType::ResourceMetrics,
        MessageType::Resource,
        MessageType::EntityRef,
        MessageType::Scope,
        MessageType::ScopeSpans,
        MessageType::ScopeLogs,
        MessageType::ScopeMetrics,
        MessageType::Span,
        MessageType::Event,
        MessageType::Link,
        MessageType::Status,
        MessageType::LogRecord,
        MessageType::Metric,
        MessageType::Gauge,
        MessageType::Sum,
        MessageType::Histogram,
        MessageType::ExponentialHistogram,
        MessageType::Summary,
        MessageType::NumberPoint,
        MessageType::HistogramPoint,
        MessageType::ExponentialPoint,
        MessageType::Buckets,
        MessageType::SummaryPoint,
        MessageType::Quantile,
        MessageType::Exemplar,
        MessageType::KeyValue,
    ];

    fn wire_type_of(json: JsonForm) -> u8 {
        match json {
            JsonForm::Fixed64 | JsonForm::Sfixed64 | JsonForm::Double => wire_type::FIXED64,
            JsonForm::Fixed32 => wire_type::FIXED32,
            _ => wire_type::VARINT,
        }
    }

    #[test]
    fn names_every_field_that_is_walked() {
        for message_type in MESSAGE_TYPES {
            let walked = fields(message_type);
            let named = json_fields(message_type);
            assert_eq!(walked.len(), named.len(), "{message_type:?}");
            for (field, name) in walked.iter().zip(named) {
                assert_eq!(field.number, name.number, "{message_type:?} {}", name.proto_name);
                match field.kind {
                    Kind::Number(wire) => assert_eq!(wire, wire_type_of(name.json), "{message_type:?} {}", name.proto_name),
                    Kind::Identifier => assert_eq!(name.json, JsonForm::HexBytes, "{message_type:?} {}", name.proto_name),
                    _ => assert_eq!(name.json, JsonForm::AsKind, "{message_type:?} {}", name.proto_name),
                }
            }
        }
    }

    #[test]
    fn copies_no_bytes_but_trace_and_span_ids() {
        for message_type in MESSAGE_TYPES {
            for (field, name) in fields(message_type).iter().zip(json_fields(message_type)) {
                if field.kind == Kind::Identifier {
                    assert!(["trace_id", "span_id", "parent_span_id"].contains(&name.proto_name), "{message_type:?} {}", name.proto_name);
                }
            }
        }
    }
}
