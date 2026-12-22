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

pub use detect::{Detector, Stats, TextOrigin};
pub use hits::{merge, redact, Hit, REDACTED};
pub use policy::{DetectionMode, Gate, Model, Policy};
pub use slot_evidence::SlotSettings;
pub use strict::{STRICT_DETECTOR, UNVERIFIED_ENTITY};
