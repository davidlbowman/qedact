use telemetry::metrics::{Kind, Metric};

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
