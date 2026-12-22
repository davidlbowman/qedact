mod aggregate;
mod attention;
mod bert;
mod linear;
mod parallel;
mod safetensors;
mod spacy;
mod tables;
mod tokenizer;

pub use attention::softmax;
use bert::Bert;
pub use bert::{gelu, normal_cdf, Config};
pub use linear::Precision;
pub use safetensors::{write_safetensors, Tensors};
pub use tokenizer::{Piece, Tokenizer};

const WINDOW_OVERLAP: usize = 64;
const CLS_AND_SEP: usize = 2;

pub struct Model {
    bert: Bert,
    tokenizer: Tokenizer,
    aggregator: Aggregator,
    threads: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aggregation {
    Simple,
    WordsAbove(f32),
    Max,
}

enum Aggregator {
    Simple,
    WordsAbove(f32),
    MaxExpandedToSpacyTokens(spacy::Tokenizer),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub score: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub id: u32,
    pub start: usize,
    pub end: usize,
    pub logits: Vec<f32>,
}

fn has_bio_prefixes(labels: &[String]) -> bool {
    labels.iter().any(|label| label.starts_with("B-") || label.starts_with("I-"))
}

impl Model {
    pub fn load(folder: &str, precision: Precision) -> Result<Model, String> {
        Model::load_with_aggregation(folder, None, precision)
    }

    pub fn load_with_aggregation(folder: &str, aggregation: Option<Aggregation>, precision: Precision) -> Result<Model, String> {
        let read = |name: &str| std::fs::read_to_string(format!("{folder}/{name}")).map_err(|error| format!("{folder}/{name}: {error}"));
        let config = Config::parse(&read("config.json")?).map_err(|error| format!("{folder}/config.json: {error}"))?;
        let tokenizer = Tokenizer::new(&read("vocab.txt")?).map_err(|error| format!("{folder}/vocab.txt: {error}"))?;
        let default_aggregation = if has_bio_prefixes(&config.labels) { Aggregation::Simple } else { Aggregation::Max };
        let aggregator = match aggregation.unwrap_or(default_aggregation) {
            Aggregation::Simple => Aggregator::Simple,
            Aggregation::WordsAbove(least) => Aggregator::WordsAbove(least),
            Aggregation::Max => Aggregator::MaxExpandedToSpacyTokens(spacy::Tokenizer::new()),
        };
        let threads = parallel::thread_count();
        let tensors = safetensors::Tensors::read(&format!("{folder}/model.safetensors"))?;
        let bert = Bert::load(&tensors, config, threads, precision).map_err(|error| format!("{folder}/model.safetensors: {error}"))?;
        Ok(Model { bert, tokenizer, aggregator, threads })
    }

    pub fn labels(&self) -> Vec<String> {
        let mut groups: Vec<String> = Vec::new();
        for label in self.bert.labels() {
            let group = label.strip_prefix("B-").or(label.strip_prefix("I-")).unwrap_or(label);
            if group != "O" && !groups.iter().any(|known| known == group) {
                groups.push(group.to_string());
            }
        }
        groups
    }

    pub fn entities(&self, text: &str) -> Vec<Entity> {
        self.entities_batch(&[text]).pop().unwrap_or_default()
    }

    pub fn entities_batch(&self, texts: &[&str]) -> Vec<Vec<Entity>> {
        entities_of_each(&[self], texts).pop().unwrap_or_default()
    }

    fn entities_from_logits(&self, texts: &[&str], pieces: &[Vec<Piece>], logits: Vec<Vec<f32>>) -> Vec<Vec<Entity>> {
        let labels = self.bert.labels();
        let label_count = labels.len();
        texts
            .iter()
            .zip(pieces)
            .zip(logits)
            .map(|((text, pieces), mut probabilities)| {
                for row in probabilities.chunks_mut(label_count) {
                    softmax(row);
                }
                let scored: Vec<aggregate::Scored> = pieces
                    .iter()
                    .zip(probabilities.chunks(label_count))
                    .map(|(piece, probabilities)| aggregate::Scored { start: piece.start, end: piece.end, continues_word: piece.continues_word, probabilities })
                    .collect();
                match &self.aggregator {
                    Aggregator::Simple => aggregate::simple(&scored, labels),
                    Aggregator::WordsAbove(least) => aggregate::words_above(*least, &scored, labels),
                    Aggregator::MaxExpandedToSpacyTokens(spacy) => spacy.expand_to_whole_tokens(text, aggregate::max(&scored, labels)),
                }
            })
            .collect()
    }

    pub fn tokens(&self, text: &str) -> Vec<Token> {
        let pieces = vec![self.tokenizer.tokenize(text)];
        let logits = logits_of_each(&[self], &[&pieces]).pop().and_then(|mut logits| logits.pop()).unwrap_or_default();
        let label_count = self.bert.labels().len();
        pieces[0]
            .iter()
            .zip(logits.chunks(label_count))
            .map(|(piece, logits)| Token { id: piece.id, start: piece.start, end: piece.end, logits: logits.to_vec() })
            .collect()
    }

    fn windows(&self, texts: &[Vec<Piece>]) -> Windows {
        let window_length = self.bert.max_positions() - CLS_AND_SEP;
        let mut sequences = Vec::new();
        let mut by_text = Vec::new();
        for pieces in texts {
            let mut windows = Vec::new();
            for start in window_starts(pieces.len(), window_length) {
                let length = window_length.min(pieces.len() - start);
                let mut ids = Vec::with_capacity(length + CLS_AND_SEP);
                ids.push(self.tokenizer.cls);
                ids.extend(pieces[start..start + length].iter().map(|piece| piece.id));
                ids.push(self.tokenizer.sep);
                windows.push(Window { sequence: sequences.len(), start, length });
                sequences.push(ids);
            }
            by_text.push(windows);
        }
        Windows { sequences, by_text }
    }

    fn token_logits(&self, texts: &[Vec<Piece>], windows_by_text: &[Vec<Window>], outputs: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let label_count = self.bert.labels().len();
        texts
            .iter()
            .zip(windows_by_text)
            .map(|(pieces, windows)| {
                let mut logits = Vec::with_capacity(pieces.len() * label_count);
                for i in 0..pieces.len() {
                    let window = windows.iter().max_by_key(|window| window.margin_around(i)).unwrap_or(&windows[0]);
                    let row = i - window.start + 1;
                    logits.extend_from_slice(&outputs[window.sequence][row * label_count..(row + 1) * label_count]);
                }
                logits
            })
            .collect()
    }
}

pub fn entities_of_each(models: &[&Model], texts: &[&str]) -> Vec<Vec<Vec<Entity>>> {
    let pieces: Vec<Vec<Vec<Piece>>> = models.iter().map(|model| texts.iter().map(|text| model.tokenizer.tokenize(text)).collect()).collect();
    let pieces_by_model: Vec<&[Vec<Piece>]> = pieces.iter().map(Vec::as_slice).collect();
    let logits = logits_of_each(models, &pieces_by_model);
    models.iter().zip(&pieces).zip(logits).map(|((model, pieces), logits)| model.entities_from_logits(texts, pieces, logits)).collect()
}

fn logits_of_each(models: &[&Model], pieces_by_model: &[&[Vec<Piece>]]) -> Vec<Vec<Vec<f32>>> {
    let mut sequences = Vec::new();
    let mut windows = Vec::new();
    for (model, pieces) in models.iter().zip(pieces_by_model) {
        let split = model.windows(pieces);
        sequences.push((&model.bert, split.sequences));
        windows.push(split.by_text);
    }
    let threads = models.iter().map(|model| model.threads).max().unwrap_or(1);
    let outputs = bert::logits_of_each(&sequences, threads);
    models.iter().zip(pieces_by_model).zip(windows.iter().zip(&outputs)).map(|((model, pieces), (windows, outputs))| model.token_logits(pieces, windows, outputs)).collect()
}

struct Windows {
    sequences: Vec<Vec<u32>>,
    by_text: Vec<Vec<Window>>,
}

struct Window {
    sequence: usize,
    start: usize,
    length: usize,
}

impl Window {
    fn margin_around(&self, token: usize) -> Option<usize> {
        let end = self.start + self.length;
        if token < self.start || token >= end { None } else { Some((token - self.start).min(end - 1 - token)) }
    }
}

fn window_starts(token_count: usize, window_length: usize) -> Vec<usize> {
    if token_count == 0 {
        return Vec::new();
    }
    let mut starts = vec![0];
    while starts[starts.len() - 1] + window_length < token_count {
        let next = starts[starts.len() - 1] + window_length - WINDOW_OVERLAP;
        starts.push(next.min(token_count - window_length));
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cover_the_text_and_overlap() {
        assert_eq!(window_starts(0, 510), Vec::<usize>::new());
        assert_eq!(window_starts(510, 510), vec![0]);
        assert_eq!(window_starts(511, 510), vec![0, 1]);
        assert_eq!(window_starts(1225, 510), vec![0, 446, 715]);
    }

    #[test]
    fn models_are_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Model>();
    }

    #[test]
    fn matches_transformers_and_presidio_when_ner_models_is_set() {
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
            for (precision, score_tolerance) in [(Precision::F32, 1e-3), (Precision::Int16, 1e-2)] {
                let model = Model::load(&format!("{models}/{name}"), precision).unwrap();
                let found: Vec<u32> = model.tokens(text).iter().map(|token| token.id).collect();
                assert_eq!(found, ids, "{name}");
                let entities = model.entities(text);
                assert_eq!(entities.len(), expected.len(), "{name} {precision:?}: {entities:?}");
                for (found, wanted) in entities.iter().zip(&expected) {
                    assert_eq!((found.start, found.end, &found.label), (wanted.start, wanted.end, &wanted.label), "{name} {precision:?}");
                    assert!((found.score - wanted.score).abs() < score_tolerance, "{name} {precision:?}: {found:?}");
                }
                assert_eq!(model.entities_batch(&[text, "", text]), vec![entities.clone(), Vec::new(), entities], "{name} {precision:?}");
            }
        }
    }
}
