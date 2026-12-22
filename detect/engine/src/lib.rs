mod batcher;
mod detect;
mod gate;
mod keyed;
mod log_templates;
mod policy;
mod recency;
mod slot_evidence;
mod strict;
mod template;

pub use detect::{merge, redact, Detector, Hit, Stats, TextOrigin};
pub use policy::{DetectionMode, Gate, Model, Policy};
pub use slot_evidence::SlotSettings;
pub use strict::{STRICT_DETECTOR, UNVERIFIED_ENTITY};

pub const REDACTED: &str = "<REDACTED>";
