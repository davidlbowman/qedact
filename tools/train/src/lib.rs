mod examples;
mod matrix;
mod network;
mod optimizer;
mod shards;
mod student;
mod weights;

#[cfg(test)]
mod tests;

pub use examples::{parse_example, Example, Labeler, STANFORD_LABELS_BY_ENTITY};
pub use network::{Network, PackedWeights, Sequence, Tally};
pub use optimizer::{Optimizer, Settings, Update};
pub use shards::ShardGradients;
pub use student::{average_models, make_student, write_model, NamedTensor, Student, CONFIG_FILE, MODEL_FILE, VOCABULARY_FILE};
pub use weights::{Layout, Weights};
