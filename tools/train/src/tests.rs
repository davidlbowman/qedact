use crate::PackedWeights;
use crate::network::{Network, Sequence};
use crate::weights::{Layout, Weights};
use ner::Config;

fn tiny_config() -> Config {
    Config {
        hidden_size: 16,
        attention_heads: 2,
        layer_count: 2,
        intermediate_size: 24,
        max_positions: 12,
        vocabulary_size: 20,
        layer_norm_eps: 1e-12,
        labels: vec!["O".to_string(), "PATIENT".to_string(), "DATE".to_string()],
    }
}

fn pseudo_random(index: usize, salt: usize) -> f32 {
    let mut state = (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (salt as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    state ^= state >> 29;
    state = state.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state ^= state >> 32;
    (state % 20001) as f32 / 10000.0 - 1.0
}

fn tiny_weights() -> Weights {
    let config = tiny_config();
    let layout = Layout::new(&config, 2);
    let mut parameters = vec![0.0f32; layout.parameter_count];
    for entry in &layout.entries {
        let is_norm_weight = entry.name.ends_with("LayerNorm.weight");
        for index in entry.range.clone() {
            let noise = pseudo_random(index, 1);
            parameters[index] = if is_norm_weight { 1.0 + 0.2 * noise } else { 0.4 * noise };
        }
    }
    let word_embeddings = (0..config.vocabulary_size * config.hidden_size).map(|index| 0.5 * pseudo_random(index, 2)).collect();
    Weights { layout, word_embeddings, parameters }
}

fn tiny_sequences() -> Vec<Sequence> {
    vec![
        Sequence { ids: vec![2, 5, 9, 11, 3], labels: vec![-1, 0, 1, 1, -1] },
        Sequence { ids: vec![2, 7, 7, 14, 19, 4, 3], labels: vec![-1, 2, 0, 1, 0, 2, -1] },
    ]
}

fn loss(weights: &Weights) -> f64 {
    let mut ignored = vec![0.0f32; weights.layout.parameter_count];
    Network::new(weights, &PackedWeights::new(weights, 1), 1).accumulate_gradients(&tiny_sequences(), 1.0, &mut ignored).loss
}

#[test]
fn gradients_match_finite_differences_in_every_tensor() {
    let mut weights = tiny_weights();
    let mut gradients = vec![0.0f32; weights.layout.parameter_count];
    Network::new(&weights, &PackedWeights::new(&weights, 1), 3).accumulate_gradients(&tiny_sequences(), 1.0, &mut gradients);
    let step = 1e-2f32;
    let entries: Vec<(String, std::ops::Range<usize>)> = weights.layout.entries.iter().map(|entry| (entry.name.clone(), entry.range.clone())).collect();
    let mut checked = 0;
    for (name, range) in entries {
        for pick in 0..3 {
            let index = range.start + (pick * 7919 + 13) % range.len();
            let original = weights.parameters[index];
            weights.parameters[index] = original + step;
            let above = loss(&weights);
            weights.parameters[index] = original - step;
            let below = loss(&weights);
            weights.parameters[index] = original;
            let numerical = ((above - below) / (2.0 * step as f64)) as f32;
            let analytic = gradients[index];
            let tolerance = 2e-3 + 0.03 * numerical.abs().max(analytic.abs());
            assert!((numerical - analytic).abs() <= tolerance, "{name}[{index}]: numerical {numerical}, analytic {analytic}");
            checked += 1;
        }
    }
    assert!(checked > 90);
    assert!(gradients.iter().any(|gradient| gradient.abs() > 1e-2));
}

#[test]
fn position_and_token_type_gradients_only_touch_rows_that_were_used() {
    let weights = tiny_weights();
    let mut gradients = vec![0.0f32; weights.layout.parameter_count];
    Network::new(&weights, &PackedWeights::new(&weights, 1), 2).accumulate_gradients(&tiny_sequences(), 1.0, &mut gradients);
    let hidden = weights.layout.hidden_size;
    let positions = weights.layout.position_embeddings.clone();
    assert!(gradients[positions.start + 6 * hidden..positions.start + 7 * hidden].iter().any(|gradient| *gradient != 0.0));
    assert!(gradients[positions.start + 7 * hidden..positions.end].iter().all(|gradient| *gradient == 0.0));
    let token_types = weights.layout.token_type_embeddings.clone();
    assert!(gradients[token_types.start + hidden..token_types.end].iter().all(|gradient| *gradient == 0.0));
}

#[test]
fn the_forward_pass_gives_what_ner_infers_when_ner_models_is_set() {
    let Ok(models) = std::env::var("NER_MODELS") else {
        eprintln!("skipped: NER_MODELS is not set");
        return;
    };
    let folder = format!("{models}/stanford-deidentifier-base");
    let config = Config::parse(&std::fs::read_to_string(format!("{folder}/config.json")).unwrap()).unwrap();
    let tokenizer = ner::Tokenizer::new(&std::fs::read_to_string(format!("{folder}/vocab.txt")).unwrap()).unwrap();
    let weights = Weights::load(&ner::Tensors::read(&format!("{folder}/model.safetensors")).unwrap(), &config).unwrap();
    let model = ner::Model::load(&folder, ner::Precision::F32).unwrap();
    let text = "patient Jean-Luc Picard admitted to St. Mary's Hospital on 2024-03-01";
    let mut ids = vec![tokenizer.cls];
    ids.extend(tokenizer.tokenize(text).iter().map(|piece| piece.id));
    ids.push(tokenizer.sep);
    let labels = vec![-1; ids.len()];
    let logits = Network::new(&weights, &PackedWeights::new(&weights, 1), 4).logits(&[Sequence { ids, labels }]).remove(0);
    let label_count = config.labels.len();
    for (row, token) in model.tokens(text).iter().enumerate() {
        let trained = &logits[(row + 1) * label_count..(row + 2) * label_count];
        for (found, wanted) in trained.iter().zip(&token.logits) {
            assert!((found - wanted).abs() < 2e-3, "token {row}: {found} vs {wanted}");
        }
    }
}

#[test]
fn frozen_layers_get_no_gradient_and_the_rest_get_the_same_one() {
    let full_weights = tiny_weights();
    let mut full = vec![0.0f32; full_weights.layout.parameter_count];
    Network::new(&full_weights, &PackedWeights::new(&full_weights, 1), 2).accumulate_gradients(&tiny_sequences(), 1.0, &mut full);
    let mut frozen_weights = tiny_weights();
    frozen_weights.layout.freeze_layers_below(1);
    let mut partial = vec![0.0f32; frozen_weights.layout.parameter_count];
    Network::new(&frozen_weights, &PackedWeights::new(&frozen_weights, 1), 2).accumulate_gradients(&tiny_sequences(), 1.0, &mut partial);
    for entry in &frozen_weights.layout.entries {
        let range = entry.range.clone();
        if entry.trainable {
            assert_eq!(partial[range.clone()], full[range], "{}", entry.name);
        } else {
            assert!(partial[range].iter().all(|gradient| *gradient == 0.0), "{}", entry.name);
        }
    }
    assert!(frozen_weights.layout.trained_parameter_count() < frozen_weights.layout.parameter_count);
    assert!(frozen_weights.layout.entries.iter().any(|entry| entry.name.starts_with("bert.encoder.layer.1.") && entry.trainable));
    assert!(frozen_weights.layout.entries.iter().all(|entry| !entry.name.starts_with("bert.encoder.layer.0.") || !entry.trainable));
}
