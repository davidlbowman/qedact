mod examples;
mod matrix;
mod network;
mod optimizer;
mod student;
mod weights;

#[cfg(test)]
mod tests;

pub use examples::{parse_example, Example, Labeler, STANFORD_LABELS_BY_ENTITY};
pub use network::{Network, Sequence, Tally};
pub use optimizer::{AdamW, Settings, Update};
pub use weights::{Layout, Weights};
pub use student::{make_student, Student};
