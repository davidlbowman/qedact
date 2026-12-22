mod batcher;
mod detect;
mod gate;
mod keyed;
mod log_templates;
mod policy;
mod recency;
mod slot_evidence;
mod template;
mod unverified;

pub use detect::{Detector, Stats, TextOrigin};
pub use hits::{merge, redact, Hit, REDACTED};
pub use policy::{DetectionMode, Gate, Model, Policy};
pub use slot_evidence::SlotSettings;
pub use unverified::{STRICT_DETECTOR, UNVERIFIED_ENTITY};
