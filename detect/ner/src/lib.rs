//! Named entities in text, from a BERT token-classification model (Hugging Face's
//! `BertForTokenClassification`), with the results that `transformers` and Presidio give.
//!
//! A model directory holds `config.json`, `vocab.txt` and `model.safetensors`. Text is split into
//! WordPiece tokens with their byte offsets, run through the model in windows of at most 512
//! tokens, and each token's label probabilities are grouped into entities.

mod aggregate;
mod bert;
mod linear;
mod parallel;
mod safetensors;
mod spacy;
mod tables;
mod tokenizer;

use bert::{Bert, Config};
pub use linear::Precision;
use tokenizer::{Piece, Tokenizer};

/// Tokens that windows of a long text share with their neighbours.
const OVERLAP: usize = 128;

pub struct Model {
    bert: Bert,
    tokenizer: Tokenizer,
    aggregation: Aggregation,
    /// spaCy's token boundaries, for `Aggregation::Max`.
    words: Option<spacy::Tokenizer>,
    threads: usize,
}

/// How token predictions become entities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aggregation {
    /// The pipeline's "simple": each token takes its likeliest label, and neighbouring tokens of
    /// one entity group merge, unless the later begins with `B-`. Presidio's
    /// `HuggingFaceNerRecognizer` runs models this way.
    Simple,
    /// The pipeline's "max": a word takes the label of its likeliest token, and neighbouring
    /// words of one group merge. Then, as Presidio's `TransformersNlpEngine` does, each entity
    /// widens to whole spaCy tokens (`alignment_mode` "expand"), and one that overlaps the entity
    /// before it is dropped.
    Max,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// Byte offsets in the text.
    pub start: usize,
    pub end: usize,
    /// The entity group, without a `B-` or `I-`, such as "PER" or "PATIENT".
    pub label: String,
    /// The mean of its tokens' or words' probabilities.
    pub score: f32,
}

/// A token of a text, and the model's logits for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub id: u32,
    /// Byte offsets in the text.
    pub start: usize,
    pub end: usize,
    pub logits: Vec<f32>,
}

impl Model {
    /// Loads the model in `dir`. Labels with `B-` and `I-` prefixes get `Aggregation::Simple`,
    /// and plain labels `Aggregation::Max`, as the two models that Presidio ran were set up.
    pub fn load(dir: &str) -> Result<Model, String> {
        Model::open(dir, None, Precision::F32)
    }

    /// Loads the model in `dir`, to aggregate its predictions as `aggregation` says.
    pub fn load_with(dir: &str, aggregation: Aggregation) -> Result<Model, String> {
        Model::open(dir, Some(aggregation), Precision::F32)
    }

    /// Loads the model in `dir`, with its dense layers' weights in `precision`, and its
    /// aggregation as `load` chooses it.
    pub fn load_in(dir: &str, precision: Precision) -> Result<Model, String> {
        Model::open(dir, None, precision)
    }

    /// The same, with the aggregation given, if it is.
    pub fn open(dir: &str, aggregation: Option<Aggregation>, precision: Precision) -> Result<Model, String> {
        let read = |name: &str| std::fs::read_to_string(format!("{dir}/{name}")).map_err(|e| format!("{dir}/{name}: {e}"));
        let config = Config::parse(&read("config.json")?).map_err(|e| format!("{dir}/config.json: {e}"))?;
        let tokenizer = Tokenizer::new(&read("vocab.txt")?).map_err(|e| format!("{dir}/vocab.txt: {e}"))?;
        let prefixed = config.labels.iter().any(|l| l.starts_with("B-") || l.starts_with("I-"));
        let aggregation = aggregation.unwrap_or(if prefixed { Aggregation::Simple } else { Aggregation::Max });
        let threads = parallel::threads();
        let tensors = safetensors::Tensors::read(&format!("{dir}/model.safetensors"))?;
        let bert = Bert::load(&tensors, config, threads, precision).map_err(|e| format!("{dir}/model.safetensors: {e}"))?;
        let words = if aggregation == Aggregation::Max { Some(spacy::Tokenizer::new()) } else { None };
        Ok(Model { bert, tokenizer, aggregation, words, threads })
    }

    /// The entity groups it can find, in the order of their first label.
    pub fn labels(&self) -> Vec<String> {
        let mut groups: Vec<String> = Vec::new();
        for label in self.bert.labels() {
            let group = label.strip_prefix("B-").or(label.strip_prefix("I-")).unwrap_or(label);
            if group != "O" && !groups.iter().any(|g| g == group) {
                groups.push(group.to_string());
            }
        }
        groups
    }

    pub fn entities(&self, text: &str) -> Vec<Entity> {
        self.entities_batch(&[text]).pop().unwrap_or_default()
    }

    /// The entities of each text, as `entities` finds them; the texts share passes through the model.
    pub fn entities_batch(&self, texts: &[&str]) -> Vec<Vec<Entity>> {
        let pieces: Vec<Vec<Piece>> = texts.iter().map(|text| self.tokenizer.tokenize(text)).collect();
        let logits = self.logits(&pieces);
        let labels = self.bert.labels();
        let n = labels.len();
        texts
            .iter()
            .zip(&pieces)
            .zip(logits)
            .map(|((text, pieces), mut probabilities)| {
                for row in probabilities.chunks_mut(n) {
                    bert::softmax(row);
                }
                let scored: Vec<aggregate::Scored> = pieces
                    .iter()
                    .zip(probabilities.chunks(n))
                    .map(|(p, probabilities)| aggregate::Scored { start: p.start, end: p.end, continues: p.continues, probabilities })
                    .collect();
                match (&self.words, self.aggregation) {
                    (Some(words), Aggregation::Max) => words.expand(text, aggregate::max(&scored, labels)),
                    _ => aggregate::simple(&scored, labels),
                }
            })
            .collect()
    }

    /// The tokens of `text`, with their logits.
    pub fn tokens(&self, text: &str) -> Vec<Token> {
        let pieces = vec![self.tokenizer.tokenize(text)];
        let logits = self.logits(&pieces).pop().unwrap_or_default();
        let n = self.bert.labels().len();
        pieces[0].iter().zip(logits.chunks(n)).map(|(p, l)| Token { id: p.id, start: p.start, end: p.end, logits: l.to_vec() }).collect()
    }

    /// Each text's tokens' logits, one row of labels per token. A text longer than a window is
    /// run in overlapping windows, and each token takes its logits from the window in which it
    /// is farthest from an edge.
    fn logits(&self, texts: &[Vec<Piece>]) -> Vec<Vec<f32>> {
        let span = self.bert.positions() - 2;
        let mut sequences = Vec::new();
        let mut plans = Vec::new();
        for pieces in texts {
            let mut plan = Vec::new();
            for start in windows(pieces.len(), span) {
                let len = span.min(pieces.len() - start);
                let mut ids = Vec::with_capacity(len + 2);
                ids.push(self.tokenizer.cls);
                ids.extend(pieces[start..start + len].iter().map(|p| p.id));
                ids.push(self.tokenizer.sep);
                plan.push((sequences.len(), start, len));
                sequences.push(ids);
            }
            plans.push(plan);
        }
        let outputs = self.bert.logits(&sequences, self.threads);
        let n = self.bert.labels().len();
        texts
            .iter()
            .zip(&plans)
            .map(|(pieces, plan)| {
                let mut logits = Vec::with_capacity(pieces.len() * n);
                for i in 0..pieces.len() {
                    let margin = |&&(_, start, len): &&(usize, usize, usize)| {
                        if i < start || i >= start + len { None } else { Some((i - start).min(start + len - 1 - i)) }
                    };
                    let &(sequence, start, _) = plan.iter().max_by_key(|w| margin(w)).unwrap_or(&plan[0]);
                    let row = i - start + 1;
                    logits.extend_from_slice(&outputs[sequence][row * n..(row + 1) * n]);
                }
                logits
            })
            .collect()
    }
}

/// The starts of the windows of `span` tokens that cover `count`, each overlapping the next by
/// at least `OVERLAP`; none if there are no tokens.
fn windows(count: usize, span: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    let mut starts = vec![0];
    while starts[starts.len() - 1] + span < count {
        let next = starts[starts.len() - 1] + span - OVERLAP;
        starts.push(next.min(count - span));
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cover_the_text() {
        assert_eq!(windows(0, 510), Vec::<usize>::new());
        assert_eq!(windows(510, 510), vec![0]);
        assert_eq!(windows(511, 510), vec![0, 1]);
        assert_eq!(windows(1225, 510), vec![0, 382, 715]);
    }

    #[test]
    fn models_are_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Model>();
    }

    /// Checks against what `transformers` (and Presidio, for "max") gave for the same text, if
    /// `NER_MODELS` names a directory with `dslim-bert-base-ner` and `stanford-deidentifier-base`:
    /// `bazel test //detect/ner:tests --test_env=NER_MODELS=$PWD/models`.
    #[test]
    fn agrees_with_transformers() {
        let Ok(models) = std::env::var("NER_MODELS") else {
            eprintln!("skipped: NER_MODELS is not set");
            return;
        };
        let text = "patient Jean-Luc Picard admitted to St. Mary's Hospital on 2024-03-01";
        let entity = |start, end, label: &str, score| Entity { start, end, label: label.to_string(), score };
        let cases = [
            (
                "dslim-bert-base-ner",
                vec![5351, 2893, 118, 13174, 21902, 10542, 4120, 1106, 1457, 119, 2090, 112, 188, 3355, 1113, 17881, 1527, 118, 5347, 118, 5187],
                vec![entity(8, 23, "PER", 0.97224295), entity(36, 55, "LOC", 0.99881154)],
            ),
            (
                "stanford-deidentifier-base",
                vec![2774, 8988, 1928, 17, 5874, 7271, 2211, 9723, 1942, 1955, 18, 19199, 11, 61, 3461, 1990, 17401, 1006, 17, 5167, 17, 3287],
                vec![entity(8, 23, "PATIENT", 0.97732657), entity(36, 55, "HOSPITAL", 0.99491829), entity(59, 69, "DATE", 0.99959433)],
            ),
        ];
        for (name, ids, expected) in cases {
            // In 16-bit integers, the same entities, with scores a little off.
            for (precision, tolerance) in [(Precision::F32, 1e-3), (Precision::Int16, 1e-2)] {
                let model = Model::load_in(&format!("{models}/{name}"), precision).unwrap();
                let found: Vec<u32> = model.tokens(text).iter().map(|t| t.id).collect();
                assert_eq!(found, ids, "{name}");
                let entities = model.entities(text);
                assert_eq!(entities.len(), expected.len(), "{name} {precision:?}: {entities:?}");
                for (e, x) in entities.iter().zip(&expected) {
                    assert_eq!((e.start, e.end, &e.label), (x.start, x.end, &x.label), "{name} {precision:?}");
                    assert!((e.score - x.score).abs() < tolerance, "{name} {precision:?}: {e:?}");
                }
                assert_eq!(model.entities_batch(&[text, "", text]), vec![entities.clone(), Vec::new(), entities], "{name} {precision:?}");
            }
        }
    }
}
