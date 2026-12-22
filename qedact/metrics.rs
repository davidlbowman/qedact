use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Mutex;
use std::time::Duration;

use otlp::build::{metrics_request, Resource, Scope, Value};
use otlp::field::{histogram_point, metric, metric_data, number_point};
use otlp::Message;

pub enum Kind {
    Counter,
    Gauge,
    Histogram,
}

pub struct Metric {
    pub name: &'static str,
    pub unit: &'static str,
    pub description: &'static str,
    pub kind: Kind,
}

pub static REQUESTS: Metric = Metric {
    name: "qedact.requests",
    unit: "{request}",
    description: "OTLP export requests received, by signal, protocol and outcome.",
    kind: Kind::Counter,
};
pub static REQUEST_SIZE: Metric = Metric {
    name: "qedact.request.size",
    unit: "By",
    description: "Bytes of OTLP protobuf received, after decompression, by signal and protocol.",
    kind: Kind::Counter,
};
pub static FINDINGS: Metric = Metric {
    name: "qedact.findings",
    unit: "{value}",
    description: "Values of PHI or PII found, by entity, the service that sent them, and the team that owns the code.",
    kind: Kind::Counter,
};
pub static REDACTIONS: Metric = Metric {
    name: "qedact.redactions",
    unit: "{value}",
    description: "Values replaced before forwarding; none in flag mode.",
    kind: Kind::Counter,
};
pub static DETECTION_DURATION: Metric = Metric {
    name: "qedact.detection.duration",
    unit: "s",
    description: "Time spent detecting in one request, by signal.",
    kind: Kind::Histogram,
};
pub static DETECTOR_TEXTS: Metric = Metric {
    name: "qedact.detector.texts",
    unit: "{text}",
    description: "Distinct texts given to the detector.",
    kind: Kind::Counter,
};
pub static DETECTOR_CACHE_HITS: Metric = Metric {
    name: "qedact.detector.cache.hits",
    unit: "{text}",
    description: "Texts answered from the detector's cache.",
    kind: Kind::Counter,
};
pub static DETECTOR_MODEL_READS: Metric = Metric {
    name: "qedact.detector.model.reads",
    unit: "{text}",
    description: "Texts the name models read.",
    kind: Kind::Counter,
};
pub static DETECTOR_TEMPLATE_REUSES: Metric = Metric {
    name: "qedact.detector.template.reuses",
    unit: "{text}",
    description: "Texts answered from the models' answer for the same template.",
    kind: Kind::Counter,
};
pub static DETECTOR_GATE_SKIPS: Metric = Metric {
    name: "qedact.detector.gate.skips",
    unit: "{text}",
    description: "Texts the word gate kept from the models.",
    kind: Kind::Counter,
};
pub static SLOT_INFERRED: Metric = Metric {
    name: "qedact.slot.inferred",
    unit: "{value}",
    description: "Values redacted because their slot in a log template is mostly detected as an entity.",
    kind: Kind::Counter,
};
pub static STRICT_REDACTED: Metric = Metric {
    name: "qedact.strict.redacted",
    unit: "{value}",
    description: "Values strict mode redacted because nothing showed them safe.",
    kind: Kind::Counter,
};
pub static UPSTREAM_DURATION: Metric = Metric {
    name: "qedact.upstream.duration",
    unit: "s",
    description: "Time for one send to the upstream, by signal.",
    kind: Kind::Histogram,
};
pub static UPSTREAM_ERRORS: Metric = Metric {
    name: "qedact.upstream.errors",
    unit: "{error}",
    description: "Sends the upstream failed, by signal and HTTP status, or connection.",
    kind: Kind::Counter,
};
pub static EXPORTS_SENT: Metric = Metric {
    name: "qedact.exports.sent",
    unit: "{request}",
    description: "Requests the upstream accepted, by signal.",
    kind: Kind::Counter,
};
pub static EXPORTS_RETRIED: Metric = Metric {
    name: "qedact.exports.retried",
    unit: "{retry}",
    description: "Sends tried again after a failure that may pass, by signal.",
    kind: Kind::Counter,
};
pub static EXPORTS_DROPPED: Metric = Metric {
    name: "qedact.exports.dropped",
    unit: "{request}",
    description: "Requests given up on, by signal and reason.",
    kind: Kind::Counter,
};
pub static QUEUE_SIZE: Metric = Metric {
    name: "qedact.queue.size",
    unit: "{request}",
    description: "Requests waiting in the sending queue or being sent.",
    kind: Kind::Gauge,
};
pub static QUEUE_CAPACITY: Metric = Metric {
    name: "qedact.queue.capacity",
    unit: "{request}",
    description: "Requests the sending queue holds at most.",
    kind: Kind::Gauge,
};
pub static QUEUE_BYTES: Metric = Metric {
    name: "qedact.queue.stored",
    unit: "By",
    description: "Bytes of gzipped requests in the sending queue.",
    kind: Kind::Gauge,
};
pub static QUEUE_RECOVERED: Metric = Metric {
    name: "qedact.queue.recovered",
    unit: "{request}",
    description: "Requests found in the queue folder at start, to be sent.",
    kind: Kind::Counter,
};
pub static QUEUE_DISCARDED: Metric = Metric {
    name: "qedact.queue.discarded",
    unit: "{request}",
    description: "Records in the queue folder found damaged and dropped, by reason: torn by a crash mid-write, or corrupt.",
    kind: Kind::Counter,
};
pub static POLICY_RELOADS: Metric = Metric {
    name: "qedact.policy.reloads",
    unit: "{reload}",
    description: "Policy changes read, by outcome.",
    kind: Kind::Counter,
};

const DURATION_BUCKET_BOUNDS: [f64; 14] = [0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];

type Labels = Vec<(&'static str, String)>;

enum Reading {
    Number(f64),
    Distribution { bucket_counts: Vec<u64>, sum: f64, count: u64 },
}

impl Reading {
    fn empty(kind: &Kind) -> Reading {
        match kind {
            Kind::Counter | Kind::Gauge => Reading::Number(0.0),
            Kind::Histogram => Reading::Distribution { bucket_counts: vec![0; DURATION_BUCKET_BOUNDS.len() + 1], sum: 0.0, count: 0 },
        }
    }
}

struct Series {
    metric: &'static Metric,
    reading: Reading,
}

pub struct Metrics {
    start_unix_nanos: u64,
    series: Mutex<BTreeMap<(&'static str, Labels), Series>>,
}

impl Metrics {
    pub fn new(start_unix_nanos: u64) -> Metrics {
        Metrics { start_unix_nanos, series: Mutex::new(BTreeMap::new()) }
    }

    fn update(&self, metric: &'static Metric, labels: &[(&'static str, &str)], change: impl FnOnce(&mut Reading)) {
        let key = (metric.name, labels.iter().map(|(name, value)| (*name, value.to_string())).collect());
        let mut series = self.series.lock().unwrap();
        let entry = series.entry(key).or_insert_with(|| Series { metric, reading: Reading::empty(&metric.kind) });
        change(&mut entry.reading);
    }

    pub fn add(&self, metric: &'static Metric, labels: &[(&'static str, &str)], amount: f64) {
        self.update(metric, labels, |reading| {
            if let Reading::Number(total) = reading {
                *total += amount;
            }
        });
    }

    pub fn set(&self, metric: &'static Metric, labels: &[(&'static str, &str)], value: f64) {
        self.update(metric, labels, |reading| {
            if let Reading::Number(current) = reading {
                *current = value;
            }
        });
    }

    pub fn record_duration(&self, metric: &'static Metric, labels: &[(&'static str, &str)], elapsed: Duration) {
        let seconds = elapsed.as_secs_f64();
        self.update(metric, labels, |reading| {
            if let Reading::Distribution { bucket_counts, sum, count } = reading {
                let bucket = DURATION_BUCKET_BOUNDS.iter().position(|bound| seconds <= *bound).unwrap_or(DURATION_BUCKET_BOUNDS.len());
                bucket_counts[bucket] += 1;
                *sum += seconds;
                *count += 1;
            }
        });
    }

    pub fn prometheus_text(&self) -> String {
        let series = self.series.lock().unwrap();
        let mut text = String::new();
        let mut previous_metric = "";
        for ((name, labels), Series { metric, reading }) in series.iter() {
            let family = prometheus_name(metric);
            if *name != previous_metric {
                let kind = match metric.kind {
                    Kind::Counter => "counter",
                    Kind::Gauge => "gauge",
                    Kind::Histogram => "histogram",
                };
                let _ = writeln!(text, "# HELP {family} {}", metric.description);
                let _ = writeln!(text, "# TYPE {family} {kind}");
                previous_metric = name;
            }
            match reading {
                Reading::Number(value) => write_sample(&mut text, &family, labels, None, *value),
                Reading::Distribution { bucket_counts, sum, count } => {
                    let bucket_family = format!("{family}_bucket");
                    let mut cumulative = 0;
                    for (bound, bucket_count) in DURATION_BUCKET_BOUNDS.iter().zip(bucket_counts) {
                        cumulative += bucket_count;
                        write_sample(&mut text, &bucket_family, labels, Some(&bound.to_string()), cumulative as f64);
                    }
                    write_sample(&mut text, &bucket_family, labels, Some("+Inf"), *count as f64);
                    write_sample(&mut text, &format!("{family}_sum"), labels, None, *sum);
                    write_sample(&mut text, &format!("{family}_count"), labels, None, *count as f64);
                }
            }
        }
        text
    }

    pub fn otlp_request(&self, resource: &Resource, scope: &Scope, now_unix_nanos: u64) -> Vec<u8> {
        let series = self.series.lock().unwrap();
        let mut encoded_metrics = Vec::new();
        let mut pending: Option<(&'static Metric, Message)> = None;
        for ((_, labels), Series { metric, reading }) in series.iter() {
            if pending.as_ref().is_some_and(|(current, _)| current.name != metric.name) {
                let (finished, points) = pending.take().unwrap();
                encoded_metrics.push(otlp_metric(finished, points));
            }
            let points = &mut pending.get_or_insert_with(|| (*metric, Message::new())).1;
            points.message(metric_data::DATA_POINTS, &self.otlp_point(labels, reading, now_unix_nanos));
        }
        if let Some((finished, points)) = pending {
            encoded_metrics.push(otlp_metric(finished, points));
        }
        metrics_request(resource, scope, &encoded_metrics)
    }

    fn otlp_point(&self, labels: &Labels, reading: &Reading, now_unix_nanos: u64) -> Message {
        let mut point = Message::new();
        let attributes_field = match reading {
            Reading::Number(value) => {
                point.fixed64(number_point::START_TIME, self.start_unix_nanos).fixed64(number_point::TIME, now_unix_nanos).double(number_point::AS_DOUBLE, *value);
                number_point::ATTRIBUTES
            }
            Reading::Distribution { bucket_counts, sum, count } => {
                let packed_counts: Vec<u8> = bucket_counts.iter().flat_map(|bucket_count| bucket_count.to_le_bytes()).collect();
                let packed_bounds: Vec<u8> = DURATION_BUCKET_BOUNDS.iter().flat_map(|bound| bound.to_bits().to_le_bytes()).collect();
                point
                    .fixed64(histogram_point::START_TIME, self.start_unix_nanos)
                    .fixed64(histogram_point::TIME, now_unix_nanos)
                    .fixed64(histogram_point::COUNT, *count)
                    .double(histogram_point::SUM, *sum)
                    .bytes(histogram_point::BUCKET_COUNTS, &packed_counts)
                    .bytes(histogram_point::EXPLICIT_BOUNDS, &packed_bounds);
                histogram_point::ATTRIBUTES
            }
        };
        for (name, value) in labels {
            point.message(attributes_field, &otlp::build::key_value(name, &Value::string(value)));
        }
        point
    }
}

fn otlp_metric(described: &Metric, points: Message) -> Message {
    let mut data = points;
    let mut encoded = Message::new();
    encoded.string(metric::NAME, described.name).string(metric::DESCRIPTION, described.description).string(metric::UNIT, described.unit);
    match described.kind {
        Kind::Counter => {
            data.varint(metric_data::AGGREGATION_TEMPORALITY, metric_data::CUMULATIVE).varint(metric_data::IS_MONOTONIC, 1);
            encoded.message(metric::SUM, &data);
        }
        Kind::Gauge => {
            encoded.message(metric::GAUGE, &data);
        }
        Kind::Histogram => {
            data.varint(metric_data::AGGREGATION_TEMPORALITY, metric_data::CUMULATIVE);
            encoded.message(metric::HISTOGRAM, &data);
        }
    }
    encoded
}

fn unit_suffix(unit: &str) -> &'static str {
    match unit {
        "By" => "_bytes",
        "s" => "_seconds",
        _ => "",
    }
}

pub fn prometheus_name(metric: &Metric) -> String {
    let total = if matches!(metric.kind, Kind::Counter) { "_total" } else { "" };
    format!("{}{}{total}", metric.name.replace('.', "_"), unit_suffix(metric.unit))
}

fn write_sample(text: &mut String, family: &str, labels: &Labels, bucket_bound: Option<&str>, value: f64) {
    text.push_str(family);
    let bound = bucket_bound.map(|bound| ("le", bound.to_string()));
    let all_labels: Vec<&(&str, String)> = labels.iter().chain(bound.as_ref()).collect();
    if !all_labels.is_empty() {
        text.push('{');
        for (index, (name, value)) in all_labels.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            text.push_str(name);
            text.push_str("=\"");
            push_escaped_label_value(text, value);
            text.push('"');
        }
        text.push('}');
    }
    let _ = writeln!(text, " {value}");
}

fn push_escaped_label_value(text: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '\\' => text.push_str("\\\\"),
            '"' => text.push_str("\\\""),
            '\n' => text.push_str("\\n"),
            other => text.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_prometheus_translation_of_otel_names() {
        assert_eq!(prometheus_name(&REQUESTS), "qedact_requests_total");
        assert_eq!(prometheus_name(&REQUEST_SIZE), "qedact_request_size_bytes_total");
        assert_eq!(prometheus_name(&DETECTION_DURATION), "qedact_detection_duration_seconds");
        assert_eq!(prometheus_name(&QUEUE_SIZE), "qedact_queue_size");
    }

    #[test]
    fn writes_counters_gauges_and_cumulative_histograms_as_prometheus_text() {
        let metrics = Metrics::new(0);
        metrics.add(&REQUESTS, &[("signal", "logs"), ("outcome", "accepted")], 2.0);
        metrics.add(&REQUESTS, &[("signal", "logs"), ("outcome", "accepted")], 1.0);
        metrics.set(&QUEUE_SIZE, &[], 4.0);
        metrics.record_duration(&DETECTION_DURATION, &[("signal", "traces")], Duration::from_millis(3));
        metrics.record_duration(&DETECTION_DURATION, &[("signal", "traces")], Duration::from_secs(60));
        let text = metrics.prometheus_text();
        assert!(text.contains("# TYPE qedact_requests_total counter\nqedact_requests_total{signal=\"logs\",outcome=\"accepted\"} 3\n"));
        assert!(text.contains("# TYPE qedact_queue_size gauge\nqedact_queue_size 4\n"));
        assert!(text.contains("qedact_detection_duration_seconds_bucket{signal=\"traces\",le=\"0.0025\"} 0\n"));
        assert!(text.contains("qedact_detection_duration_seconds_bucket{signal=\"traces\",le=\"0.005\"} 1\n"));
        assert!(text.contains("qedact_detection_duration_seconds_bucket{signal=\"traces\",le=\"30\"} 1\n"));
        assert!(text.contains("qedact_detection_duration_seconds_bucket{signal=\"traces\",le=\"+Inf\"} 2\n"));
        assert!(text.contains("qedact_detection_duration_seconds_count{signal=\"traces\"} 2\n"));
        assert_eq!(text.matches("# TYPE").count(), 3);
    }

    #[test]
    fn escapes_label_values() {
        let metrics = Metrics::new(0);
        metrics.add(&FINDINGS, &[("service", "a\"b\\c\nd")], 1.0);
        assert!(metrics.prometheus_text().contains("qedact_findings_total{service=\"a\\\"b\\\\c\\nd\"} 1\n"));
    }

    struct MetricNames(Vec<String>);

    impl otlp::Visitor for MetricNames {
        fn key_rule(&self, _: &str) -> otlp::KeyRule {
            otlp::KeyRule::Scan
        }

        fn visit_text(&mut self, _: &otlp::Context, field: &str, text: &str) -> Option<String> {
            if field == "metric.name" {
                self.0.push(text.to_string());
            }
            None
        }

        fn visit_key(&mut self, _: &otlp::Context, _: &str, _: &str) -> Option<String> {
            None
        }

        fn redaction(&mut self, _: &otlp::Context, _: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn encodes_an_otlp_metrics_request_with_one_metric_per_name() {
        let metrics = Metrics::new(1);
        metrics.add(&REQUESTS, &[("signal", "logs")], 5.0);
        metrics.add(&REQUESTS, &[("signal", "traces")], 1.0);
        metrics.set(&QUEUE_CAPACITY, &[], 1000.0);
        metrics.record_duration(&UPSTREAM_DURATION, &[("signal", "logs")], Duration::from_millis(40));
        let request = metrics.otlp_request(&Resource::new(), &Scope::named("qedact", "test"), 2);
        let mut names = MetricNames(Vec::new());
        otlp::rewrite(otlp::Signal::Metrics, &request, &mut names).expect("qedact's own metrics are OTLP");
        assert_eq!(names.0, vec!["qedact.queue.capacity", "qedact.requests", "qedact.upstream.duration"]);
    }
}
