//! QEDact's detection benchmark: a labeled corpus of synthetic telemetry, and the scoring of
//! `engine::Detector` against it. See `demo/eval/README.md`.

pub mod corpus;
pub mod names;
pub mod rng;
pub mod score;
pub mod templates;
