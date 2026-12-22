use telemetry::metrics::{Kind, Metric};

pub static JSON_REQUESTS: Metric = Metric {
    name: "qedact.json.requests",
    unit: "{request}",
    description: "Requests to the JSON scan API, by outcome and calling app.",
    kind: Kind::Counter,
};
pub static JSON_SCAN_DURATION: Metric = Metric {
    name: "qedact.json.scan.duration",
    unit: "s",
    description: "Time the JSON scan API takes to read, detect and redact one request.",
    kind: Kind::Histogram,
};
