//! Detection, as qedact runs it and as the evaluation measures it: the policy, the pattern
//! recognizers and NER models run over a batch of texts, their hits filtered by the policy,
//! merged by the proved `splice::merge`, and redacted by the proved `splice::splice`.

pub mod detect;
pub mod gate;
pub mod policy;
pub mod template;

pub use detect::{merge, redact, Detector, Hit, Stats};
pub use policy::{Model, Policy};

/// What a value under a sensitive key, or a text that can't be redacted in place, becomes.
pub const REDACTED: &str = "<REDACTED>";
