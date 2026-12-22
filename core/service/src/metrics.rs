use telemetry::metrics::{Kind, Metric};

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
pub static POLICY_RELOADS: Metric = Metric {
    name: "qedact.policy.reloads",
    unit: "{reload}",
    description: "Policy changes read, by outcome.",
    kind: Kind::Counter,
};
