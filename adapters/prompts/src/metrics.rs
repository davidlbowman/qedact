use telemetry::metrics::{Kind, Metric};

pub static PROMPT_REQUESTS: Metric = Metric {
    name: "qedact.prompt.requests",
    unit: "{request}",
    description: "Chat requests taken by the prompt adapter, by outcome and calling app.",
    kind: Kind::Counter,
};
pub static PROMPT_INSPECTION_DURATION: Metric = Metric {
    name: "qedact.prompt.inspection.duration",
    unit: "s",
    description: "Time qedact adds to a chat request before it goes upstream: reading, detecting and standing in.",
    kind: Kind::Histogram,
};
