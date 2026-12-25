use crate::linear::{round_weights, RoundedWeights};
use crate::safetensors::{write_tensors, Tensors, Values};

pub const WORD_EMBEDDINGS: &str = "bert.embeddings.word_embeddings.weight";
const ENCODER_PREFIX: &str = "bert.encoder.";
const WEIGHT_SUFFIX: &str = ".weight";
const SCALES_SUFFIX: &str = "_scales";
const LARGEST_ROUNDED_EMBEDDING: f32 = 127.0;
const MODEL_FILE: &str = "model.safetensors";
const FILES_BESIDE_THE_MODEL: [&str; 2] = ["config.json", "vocab.txt"];

pub enum WordEmbeddings {
    F32(Vec<f32>),
    Int8 { rounded: Vec<u8>, scales: Vec<f32> },
}

impl WordEmbeddings {
    pub fn load(tensors: &Tensors, vocabulary_size: usize, hidden: usize) -> Result<WordEmbeddings, String> {
        let scales = scales_name(WORD_EMBEDDINGS);
        if !tensors.holds(&scales) {
            return Ok(WordEmbeddings::F32(tensors.floats(WORD_EMBEDDINGS, &[vocabulary_size, hidden])?));
        }
        Ok(WordEmbeddings::Int8 { rounded: tensors.int8_bytes(WORD_EMBEDDINGS, &[vocabulary_size, hidden])?, scales: tensors.floats(&scales, &[vocabulary_size])? })
    }

    pub fn copy_row(&self, id: usize, row: &mut [f32]) {
        let hidden = row.len();
        match self {
            WordEmbeddings::F32(values) => row.copy_from_slice(&values[id * hidden..(id + 1) * hidden]),
            WordEmbeddings::Int8 { rounded, scales } => {
                let scale = scales[id];
                for (value, &byte) in row.iter_mut().zip(&rounded[id * hidden..(id + 1) * hidden]) {
                    *value = (byte as i8) as f32 * scale;
                }
            }
        }
    }
}

fn scales_name(weight: &str) -> String {
    format!("{weight}{SCALES_SUFFIX}")
}

pub fn is_packed(tensors: &Tensors) -> bool {
    tensors.holds(&scales_name(WORD_EMBEDDINGS))
}

pub fn rounded_weights(tensors: &Tensors, weight: &str, outputs: usize, inputs: usize) -> Option<Result<RoundedWeights, String>> {
    let scales = scales_name(weight);
    if !tensors.holds(&scales) {
        return None;
    }
    let read = || Ok(RoundedWeights { values: tensors.int16s(weight, &[outputs, inputs])?, scales: tensors.floats(&scales, &[outputs])? });
    Some(read())
}

fn round_embeddings(embeddings: &[f32], hidden: usize) -> (Vec<u8>, Vec<f32>) {
    let mut rounded = Vec::with_capacity(embeddings.len());
    let mut scales = Vec::with_capacity(embeddings.len() / hidden);
    for row in embeddings.chunks(hidden) {
        let largest = row.iter().fold(0.0f32, |largest, value| largest.max(value.abs()));
        let to_rounded = if largest > 0.0 { LARGEST_ROUNDED_EMBEDDING / largest } else { 0.0 };
        rounded.extend(row.iter().map(|value| (value * to_rounded).round() as i8 as u8));
        scales.push(largest / LARGEST_ROUNDED_EMBEDDING);
    }
    (rounded, scales)
}

enum Packed {
    F32(Vec<f32>),
    I16(Vec<i16>),
    I8(Vec<u8>),
}

pub fn pack_tensors(tensors: &Tensors, path: &str) -> Result<(), String> {
    let mut packed: Vec<(String, Vec<usize>, Packed)> = Vec::new();
    for name in tensors.names_in_file_order() {
        let shape = tensors.shape(name).unwrap_or_default().to_vec();
        let floats = tensors.floats(name, &shape)?;
        let is_matrix = shape.len() == 2 && name.ends_with(WEIGHT_SUFFIX);
        if is_matrix && name == WORD_EMBEDDINGS {
            let (rounded, scales) = round_embeddings(&floats, shape[1]);
            packed.push((scales_name(name), vec![shape[0]], Packed::F32(scales)));
            packed.push((name.to_string(), shape, Packed::I8(rounded)));
        } else if is_matrix && name.starts_with(ENCODER_PREFIX) {
            let rounded = round_weights(&floats, shape[0], shape[1]);
            packed.push((scales_name(name), vec![shape[0]], Packed::F32(rounded.scales)));
            packed.push((name.to_string(), shape, Packed::I16(rounded.values)));
        } else {
            packed.push((name.to_string(), shape, Packed::F32(floats)));
        }
    }
    let borrowed: Vec<(&str, Vec<usize>, Values)> = packed
        .iter()
        .map(|(name, shape, values)| {
            let values = match values {
                Packed::F32(values) => Values::F32(values),
                Packed::I16(values) => Values::I16(values),
                Packed::I8(values) => Values::I8(values),
            };
            (name.as_str(), shape.clone(), values)
        })
        .collect();
    write_tensors(path, &borrowed)
}

pub fn pack(folder: &str, packed_folder: &str) -> Result<(), String> {
    std::fs::create_dir_all(packed_folder).map_err(|error| format!("{packed_folder}: {error}"))?;
    for file in FILES_BESIDE_THE_MODEL {
        std::fs::copy(format!("{folder}/{file}"), format!("{packed_folder}/{file}")).map_err(|error| format!("{folder}/{file}: {error}"))?;
    }
    let tensors = Tensors::read(&format!("{folder}/{MODEL_FILE}"))?;
    pack_tensors(&tensors, &format!("{packed_folder}/{MODEL_FILE}")).map_err(|error| format!("{folder}/{MODEL_FILE}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Model, Precision};

    const HIDDEN: usize = 16;
    const INTERMEDIATE: usize = 32;
    const POSITIONS: usize = 8;
    const VOCABULARY: [&str; 10] = ["[PAD]", "[UNK]", "[CLS]", "[SEP]", "ada", "lovelace", "saw", "##s", ".", "the"];
    const LABELS: usize = 2;
    const CONFIG: &str = r#"{"hidden_size": 16, "num_attention_heads": 1, "num_hidden_layers": 1, "intermediate_size": 32,
        "max_position_embeddings": 8, "vocab_size": 10, "hidden_act": "gelu", "id2label": {"0": "O", "1": "B-PER"}}"#;

    fn tiny_tensors() -> Vec<(String, Vec<usize>, Vec<f32>)> {
        let layer = "bert.encoder.layer.0";
        let mut shapes: Vec<(String, Vec<usize>)> = vec![
            (WORD_EMBEDDINGS.to_string(), vec![VOCABULARY.len(), HIDDEN]),
            ("bert.embeddings.position_embeddings.weight".to_string(), vec![POSITIONS, HIDDEN]),
            ("bert.embeddings.token_type_embeddings.weight".to_string(), vec![2, HIDDEN]),
            ("bert.embeddings.LayerNorm.weight".to_string(), vec![HIDDEN]),
            ("bert.embeddings.LayerNorm.bias".to_string(), vec![HIDDEN]),
        ];
        for dense in ["attention.self.query", "attention.self.key", "attention.self.value", "attention.output.dense"] {
            shapes.push((format!("{layer}.{dense}.weight"), vec![HIDDEN, HIDDEN]));
            shapes.push((format!("{layer}.{dense}.bias"), vec![HIDDEN]));
        }
        shapes.push((format!("{layer}.intermediate.dense.weight"), vec![INTERMEDIATE, HIDDEN]));
        shapes.push((format!("{layer}.intermediate.dense.bias"), vec![INTERMEDIATE]));
        shapes.push((format!("{layer}.output.dense.weight"), vec![HIDDEN, INTERMEDIATE]));
        shapes.push((format!("{layer}.output.dense.bias"), vec![HIDDEN]));
        for norm in ["attention.output.LayerNorm", "output.LayerNorm"] {
            shapes.push((format!("{layer}.{norm}.weight"), vec![HIDDEN]));
            shapes.push((format!("{layer}.{norm}.bias"), vec![HIDDEN]));
        }
        shapes.push(("classifier.weight".to_string(), vec![LABELS, HIDDEN]));
        shapes.push(("classifier.bias".to_string(), vec![LABELS]));
        shapes
            .into_iter()
            .enumerate()
            .map(|(tensor, (name, shape))| {
                let count: usize = shape.iter().product();
                let is_norm_weight = name.ends_with("LayerNorm.weight");
                let values = (0..count).map(|index| if is_norm_weight { 1.0 } else { ((index * 37 + tensor * 11) % 23) as f32 * 0.03 - 0.33 }).collect();
                (name, shape, values)
            })
            .collect()
    }

    fn write_tiny_model(folder: &str) -> Vec<(String, Vec<usize>, Vec<f32>)> {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(format!("{folder}/config.json"), CONFIG).unwrap();
        std::fs::write(format!("{folder}/vocab.txt"), VOCABULARY.join("\n")).unwrap();
        let tensors = tiny_tensors();
        let borrowed: Vec<(&str, Vec<usize>, &[f32])> = tensors.iter().map(|(name, shape, values)| (name.as_str(), shape.clone(), values.as_slice())).collect();
        crate::write_safetensors(&format!("{folder}/{MODEL_FILE}"), &borrowed).unwrap();
        tensors
    }

    #[test]
    fn a_packed_model_holds_the_rounded_weights_and_gives_nearly_the_same_logits() {
        let folder = std::env::temp_dir().join(format!("ner-packed-{}", std::process::id())).to_string_lossy().to_string();
        let packed_folder = format!("{folder}/packed");
        let tensors = write_tiny_model(&folder);
        pack(&folder, &packed_folder).unwrap();
        let packed = Tensors::read(&format!("{packed_folder}/{MODEL_FILE}")).unwrap();
        assert!(is_packed(&packed) && !is_packed(&Tensors::read(&format!("{folder}/{MODEL_FILE}")).unwrap()));
        for (name, shape, values) in &tensors {
            if name == WORD_EMBEDDINGS {
                let WordEmbeddings::Int8 { rounded, scales } = WordEmbeddings::load(&packed, shape[0], shape[1]).unwrap() else {
                    panic!("the packed embeddings aren't rounded");
                };
                for (index, value) in values.iter().enumerate() {
                    let scale = scales[index / HIDDEN];
                    assert!(((rounded[index] as i8) as f32 * scale - value).abs() <= scale / 2.0 + 1e-6, "{name} {index}");
                }
            } else if name.starts_with(ENCODER_PREFIX) && shape.len() == 2 {
                let found = rounded_weights(&packed, name, shape[0], shape[1]).unwrap().unwrap();
                let wanted = round_weights(values, shape[0], shape[1]);
                assert!(found.values == wanted.values && found.scales == wanted.scales, "{name}");
            } else {
                assert_eq!(&packed.floats(name, shape).unwrap(), values, "{name}");
            }
        }
        assert!(pack(&packed_folder, &format!("{folder}/twice")).is_err());
        assert!(Model::load(&packed_folder, Precision::F32).is_err());
        let text = "the ada lovelace saws .";
        let plain = Model::load(&folder, Precision::Int16).unwrap().tokens(text);
        let from_packed = Model::load(&packed_folder, Precision::Int16).unwrap().tokens(text);
        assert_eq!(plain.len(), 6);
        for (plain, packed) in plain.iter().zip(&from_packed) {
            assert_eq!((plain.id, plain.start, plain.end), (packed.id, packed.start, packed.end));
            for (plain, packed) in plain.logits.iter().zip(&packed.logits) {
                assert!((plain - packed).abs() < 0.05, "{plain} vs {packed}");
            }
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
