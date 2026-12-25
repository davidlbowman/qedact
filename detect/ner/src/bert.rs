use crate::attention::head_attention;
use crate::linear::{round_weights, Linear, Precision, RoundedWeights, INT16_TILE_ROWS};
use crate::packed::{self, WordEmbeddings};
use crate::parallel::{self, Team};
use crate::safetensors::Tensors;
use crate::tile::LANES;
use std::ops::Range;
use std::simd::{cmp::SimdPartialOrd, f32x8, num::SimdFloat, Select, StdFloat};

const MOST_ROWS_PER_PASS: usize = 512;
const DEFAULT_FEWEST_TEAM_MEMBERS: usize = 4;
const FEWEST_ROWS_PER_MEMBER: usize = 4;
const HEAD_SIZE_MULTIPLE: usize = 16;
const DEFAULT_LAYER_NORM_EPSILON: f64 = 1e-12;

pub fn fewest_team_members() -> usize {
    parallel::count_from_environment("NER_TEAM").filter(|&count| count > 0).unwrap_or(DEFAULT_FEWEST_TEAM_MEMBERS)
}

pub struct Config {
    pub hidden_size: usize,
    pub attention_heads: usize,
    pub layer_count: usize,
    pub intermediate_size: usize,
    pub max_positions: usize,
    pub vocabulary_size: usize,
    pub layer_norm_epsilon: f32,
    pub labels: Vec<String>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let value = json::parse(text).map_err(|error| format!("byte {}: {}", error.at, error.reason))?;
        let size = |key: &str| value.get(key).and_then(json::Value::as_u64).map(|size| size as usize).ok_or(format!("no {key}"));
        let activation = value.get("hidden_act").and_then(json::Value::as_str).unwrap_or("gelu");
        if activation != "gelu" {
            return Err(format!("hidden_act {activation} isn't gelu"));
        }
        let Some(json::Value::Object(names)) = value.get("id2label") else {
            return Err("no id2label".to_string());
        };
        let mut labels = vec![String::new(); names.len()];
        for (index, name) in names {
            let label = index.parse::<usize>().ok().and_then(|index| labels.get_mut(index)).ok_or(format!("label index {index}"))?;
            *label = name.as_str().ok_or("a label isn't text")?.to_string();
        }
        let config = Config {
            hidden_size: size("hidden_size")?,
            attention_heads: size("num_attention_heads")?,
            layer_count: size("num_hidden_layers")?,
            intermediate_size: size("intermediate_size")?,
            max_positions: size("max_position_embeddings")?,
            vocabulary_size: size("vocab_size")?,
            layer_norm_epsilon: value.get("layer_norm_eps").and_then(json::Value::as_f64).unwrap_or(DEFAULT_LAYER_NORM_EPSILON) as f32,
            labels,
        };
        let heads_divide_hidden = config.attention_heads != 0 && config.hidden_size % config.attention_heads == 0;
        if !heads_divide_hidden || config.head_size() % HEAD_SIZE_MULTIPLE != 0 {
            return Err(format!("each head's size must be a multiple of {HEAD_SIZE_MULTIPLE}"));
        }
        Ok(config)
    }

    fn head_size(&self) -> usize {
        self.hidden_size / self.attention_heads
    }
}

pub struct Bert {
    config: Config,
    word_embeddings: WordEmbeddings,
    position_embeddings: Vec<f32>,
    token_type_embedding: Vec<f32>,
    embedding_norm: LayerNorm,
    layers: Vec<EncoderLayer>,
    classifier: Linear,
}

struct EncoderLayer {
    queries_keys_values_by_head: Linear,
    attention_output: Linear,
    attention_norm: LayerNorm,
    intermediate: Linear,
    output: Linear,
    output_norm: LayerNorm,
}

struct LayerNorm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Bert {
    pub fn load(tensors: &Tensors, config: Config, threads: usize, precision: Precision) -> Result<Bert, String> {
        let (hidden, intermediate) = (config.hidden_size, config.intermediate_size);
        if precision == Precision::F32 && packed::is_packed(tensors) {
            return Err("a packed model has 16-bit weights, so it runs only with the precision int16".to_string());
        }
        let tensor = |name: &str, shape: &[usize]| tensors.floats(name, shape);
        let layer_norm = |prefix: &str| -> Result<LayerNorm, String> {
            Ok(LayerNorm { weight: tensor(&format!("{prefix}.weight"), &[hidden])?, bias: tensor(&format!("{prefix}.bias"), &[hidden])? })
        };
        let rounded = |prefix: &str, outputs: usize, inputs: usize| -> Result<RoundedWeights, String> {
            let name = format!("{prefix}.weight");
            match packed::rounded_weights(tensors, &name, outputs, inputs) {
                Some(rounded) => rounded,
                None => Ok(round_weights(&tensor(&name, &[outputs, inputs])?, outputs, inputs)),
            }
        };
        let linear = |prefix: &str, outputs: usize, inputs: usize| -> Result<Linear, String> {
            let bias = tensor(&format!("{prefix}.bias"), &[outputs])?;
            Ok(match precision {
                Precision::Int16 => Linear::from_rounded(rounded(prefix, outputs, inputs)?, &bias, outputs, inputs),
                Precision::F32 => Linear::new(&tensor(&format!("{prefix}.weight"), &[outputs, inputs])?, &bias, outputs, inputs),
            })
        };
        let heads = config.attention_heads;
        let queries_keys_values_by_head = |prefix: &str| -> Result<Linear, String> {
            let projections = ["query", "key", "value"].map(|projection| format!("{prefix}.attention.self.{projection}"));
            let mut biases = Vec::new();
            for projection in &projections {
                biases.push(tensor(&format!("{projection}.bias"), &[hidden])?);
            }
            let bias = by_head(&biases, heads, 1);
            match precision {
                Precision::Int16 => {
                    let (mut values, mut scales) = (Vec::new(), Vec::new());
                    for projection in &projections {
                        let rounded = rounded(projection, hidden, hidden)?;
                        values.push(rounded.values);
                        scales.push(rounded.scales);
                    }
                    let rounded = RoundedWeights { values: by_head(&values, heads, hidden), scales: by_head(&scales, heads, 1) };
                    Ok(Linear::from_rounded(rounded, &bias, 3 * hidden, hidden))
                }
                Precision::F32 => {
                    let mut weights = Vec::new();
                    for projection in &projections {
                        weights.push(tensor(&format!("{projection}.weight"), &[hidden, hidden])?);
                    }
                    Ok(Linear::new(&by_head(&weights, heads, hidden), &bias, 3 * hidden, hidden))
                }
            }
        };
        let layers = parallel::map(config.layer_count, threads, &|_, index| -> Result<EncoderLayer, String> {
            let prefix = format!("bert.encoder.layer.{index}");
            Ok(EncoderLayer {
                queries_keys_values_by_head: queries_keys_values_by_head(&prefix)?,
                attention_output: linear(&format!("{prefix}.attention.output.dense"), hidden, hidden)?,
                attention_norm: layer_norm(&format!("{prefix}.attention.output.LayerNorm"))?,
                intermediate: linear(&format!("{prefix}.intermediate.dense"), intermediate, hidden)?,
                output: linear(&format!("{prefix}.output.dense"), hidden, intermediate)?,
                output_norm: layer_norm(&format!("{prefix}.output.LayerNorm"))?,
            })
        });
        let token_type_embeddings = tensor("bert.embeddings.token_type_embeddings.weight", &[2, hidden])
            .or_else(|_| tensor("bert.embeddings.token_type_embeddings.weight", &[1, hidden]))?;
        let label_count = config.labels.len();
        Ok(Bert {
            word_embeddings: WordEmbeddings::load(tensors, config.vocabulary_size, hidden)?,
            position_embeddings: tensor("bert.embeddings.position_embeddings.weight", &[config.max_positions, hidden])?,
            token_type_embedding: token_type_embeddings[..hidden].to_vec(),
            embedding_norm: layer_norm("bert.embeddings.LayerNorm")?,
            layers: layers.into_iter().collect::<Result<_, _>>()?,
            classifier: Linear::new(&tensor("classifier.weight", &[label_count, hidden])?, &tensor("classifier.bias", &[label_count])?, label_count, hidden),
            config,
        })
    }

    pub fn labels(&self) -> &[String] {
        &self.config.labels
    }

    pub fn max_positions(&self) -> usize {
        self.config.max_positions
    }

    fn logits_in_one_pass(&self, sequences: &[&[u32]], members: usize) -> Vec<Vec<f32>> {
        let mut spans = Vec::with_capacity(sequences.len());
        let mut rows = Vec::new();
        for sequence in sequences {
            spans.push((rows.len(), sequence.len()));
            for (position, &id) in sequence.iter().enumerate() {
                rows.push(((id as usize).min(self.config.vocabulary_size - 1), position.min(self.config.max_positions - 1)));
            }
        }
        let total = rows.len();
        let hidden = self.config.hidden_size;
        let label_count = self.config.labels.len();
        let logits = parallel::run_team(members.min(total / FEWEST_ROWS_PER_MEMBER), &|team: &Team| {
            let own_rows = parallel::share_of_groups(total, INT16_TILE_ROWS, team.member, team.members);
            let mut states = Vec::with_capacity(own_rows.len() * hidden);
            let mut word = vec![0.0f32; hidden];
            for &(id, position) in &rows[own_rows.clone()] {
                self.word_embeddings.copy_row(id, &mut word);
                let place = &self.position_embeddings[position * hidden..(position + 1) * hidden];
                states.extend((0..hidden).map(|dimension| (word[dimension] + self.token_type_embedding[dimension]) + place[dimension]));
            }
            for row in states.chunks_mut(hidden) {
                self.embedding_norm.apply(row, self.config.layer_norm_epsilon);
            }
            for layer in &self.layers {
                states = self.encoder_layer(layer, &states, own_rows.clone(), &spans, team);
            }
            team.exchange(self.classifier.apply(&states), |parts| parts.concat())
        });
        spans.iter().map(|&(start, length)| logits[start * label_count..(start + length) * label_count].to_vec()).collect()
    }

    fn encoder_layer(&self, layer: &EncoderLayer, input: &[f32], own_rows: Range<usize>, spans: &[(usize, usize)], team: &Team) -> Vec<f32> {
        let context = team.exchange(layer.queries_keys_values_by_head.apply_as_member(input, team.member, team.members), |parts| self.attention(parts, own_rows, spans));
        let attended = self.dense_add_norm(&layer.attention_output, &context, input, &layer.attention_norm, team);
        let mut activated = layer.intermediate.apply_as_member(&attended, team.member, team.members);
        gelu(&mut activated);
        self.dense_add_norm(&layer.output, &activated, &attended, &layer.output_norm, team)
    }

    fn dense_add_norm(&self, dense: &Linear, input: &[f32], residual: &[f32], norm: &LayerNorm, team: &Team) -> Vec<f32> {
        let hidden = self.config.hidden_size;
        let mut output = dense.apply_as_member(input, team.member, team.members);
        for (row, residual_row) in output.chunks_mut(hidden).zip(residual.chunks(hidden)) {
            for (value, residual_value) in row.iter_mut().zip(residual_row) {
                *value += residual_value;
            }
            norm.apply(row, self.config.layer_norm_epsilon);
        }
        output
    }

    fn attention(&self, queries_keys_values: &[&[f32]], own_rows: Range<usize>, spans: &[(usize, usize)]) -> Vec<f32> {
        let (hidden, head_size) = (self.config.hidden_size, self.config.head_size());
        let row_width = 3 * hidden;
        let rows: Vec<&[f32]> = queries_keys_values.iter().flat_map(|part| part.chunks(row_width)).collect();
        let mut context = vec![0.0f32; own_rows.len() * hidden];
        for &(start, length) in spans {
            let queries = own_rows.start.max(start)..own_rows.end.min(start + length);
            if queries.start >= queries.end {
                continue;
            }
            let span_rows = &rows[start..start + length];
            for head in 0..self.config.attention_heads {
                let attended = head_attention(span_rows, head * 3 * head_size, head_size, queries.start - start..queries.end - start);
                for (row, attended) in queries.clone().zip(attended.chunks(head_size)) {
                    let from = (row - own_rows.start) * hidden + head * head_size;
                    context[from..from + head_size].copy_from_slice(attended);
                }
            }
        }
        context
    }
}

fn by_head<Value: Copy>(projections: &[Vec<Value>], heads: usize, row_width: usize) -> Vec<Value> {
    let rows_per_head = projections.first().map_or(0, |projection| projection.len() / row_width / heads);
    let head_width = rows_per_head * row_width;
    let mut joined = Vec::with_capacity(projections.len() * heads * head_width);
    for head in 0..heads {
        for projection in projections {
            joined.extend_from_slice(&projection[head * head_width..(head + 1) * head_width]);
        }
    }
    joined
}

struct Pass {
    model: usize,
    sequences: Vec<usize>,
    rows: usize,
}

fn passes_of(model: usize, sequences: &[Vec<u32>]) -> Vec<Pass> {
    let mut longest_first: Vec<usize> = (0..sequences.len()).collect();
    longest_first.sort_by_key(|&sequence| std::cmp::Reverse(sequences[sequence].len()));
    let mut passes: Vec<Pass> = Vec::new();
    for sequence in longest_first {
        let length = sequences[sequence].len();
        match passes.last_mut() {
            Some(pass) if pass.rows + length <= MOST_ROWS_PER_PASS => {
                pass.sequences.push(sequence);
                pass.rows += length;
            }
            _ => passes.push(Pass { model, sequences: vec![sequence], rows: length }),
        }
    }
    passes
}

pub fn logits_of_each(models: &[(&Bert, Vec<Vec<u32>>)], threads: usize, fewest_team_members: usize) -> Vec<Vec<Vec<f32>>> {
    let mut passes: Vec<Pass> = models.iter().enumerate().flat_map(|(model, (_, sequences))| passes_of(model, sequences)).collect();
    passes.sort_by_key(|pass| std::cmp::Reverse(pass.rows));
    let team_count = passes.len().min(threads.div_ceil(fewest_team_members)).max(1);
    let logits_by_pass = parallel::map(passes.len(), team_count, &|worker, pass| {
        let members = parallel::share_size(threads, worker, team_count);
        let (bert, sequences) = &models[passes[pass].model];
        let sequences: Vec<&[u32]> = passes[pass].sequences.iter().map(|&sequence| sequences[sequence].as_slice()).collect();
        bert.logits_in_one_pass(&sequences, members)
    });
    let mut logits: Vec<Vec<Vec<f32>>> = models.iter().map(|(_, sequences)| vec![Vec::new(); sequences.len()]).collect();
    for (pass, pass_logits) in passes.iter().zip(logits_by_pass) {
        for (&sequence, sequence_logits) in pass.sequences.iter().zip(pass_logits) {
            logits[pass.model][sequence] = sequence_logits;
        }
    }
    logits
}

impl LayerNorm {
    fn apply(&self, row: &mut [f32], epsilon: f32) {
        let count = row.len() as f32;
        let mean = sum_of(row, |lanes| lanes) / count;
        let lanes_mean = f32x8::splat(mean);
        let variance = sum_of(row, |lanes| (lanes - lanes_mean) * (lanes - lanes_mean)) / count;
        let scale = 1.0 / (variance + epsilon).sqrt();
        for ((value, weight), bias) in row.iter_mut().zip(&self.weight).zip(&self.bias) {
            *value = ((*value - mean) * scale) * weight + bias;
        }
    }
}

fn sum_of<Term: Fn(f32x8) -> f32x8>(row: &[f32], term: Term) -> f32 {
    row.chunks_exact(LANES).fold(f32x8::splat(0.0), |sum, lanes| sum + term(f32x8::from_slice(lanes))).reduce_sum()
}

const NUMERICAL_RECIPES_ERFC_COEFFICIENTS: [f32; 10] =
    [-1.26551223, 1.00002368, 0.37409196, 0.09678418, -0.18628806, 0.27886807, -1.13520398, 1.48851587, -0.82215223, 0.17087277];

pub fn gelu(values: &mut [f32]) {
    map_lanes(values, gelu_lanes);
}

pub fn normal_cdf(values: &mut [f32]) {
    map_lanes(values, normal_cdf_lanes);
}

fn map_lanes(values: &mut [f32], function: fn(f32x8) -> f32x8) {
    let whole_lanes = values.len() / LANES * LANES;
    for lanes in values[..whole_lanes].chunks_exact_mut(LANES) {
        function(f32x8::from_slice(lanes)).copy_to_slice(lanes);
    }
    if whole_lanes < values.len() {
        let remaining = values.len() - whole_lanes;
        let mut rest = [0.0f32; LANES];
        rest[..remaining].copy_from_slice(&values[whole_lanes..]);
        let mut mapped = [0.0f32; LANES];
        function(f32x8::from_array(rest)).copy_to_slice(&mut mapped);
        values[whole_lanes..].copy_from_slice(&mapped[..remaining]);
    }
}

fn gelu_lanes(input: f32x8) -> f32x8 {
    input * normal_cdf_lanes(input)
}

fn normal_cdf_lanes(input: f32x8) -> f32x8 {
    let scaled = input.abs() * f32x8::splat(std::f32::consts::FRAC_1_SQRT_2);
    let one = f32x8::splat(1.0);
    let reciprocal = one / (one + f32x8::splat(0.5) * scaled);
    let coefficients = NUMERICAL_RECIPES_ERFC_COEFFICIENTS;
    let mut polynomial = f32x8::splat(coefficients[9]);
    for power in (0..9).rev() {
        polynomial = polynomial.mul_add(reciprocal, f32x8::splat(coefficients[power]));
    }
    let error_function_complement = reciprocal * (polynomial - scaled * scaled).exp();
    let half_complement = f32x8::splat(0.5) * error_function_complement;
    input.simd_ge(f32x8::splat(0.0)).select(one - half_complement, half_complement)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn erf_by_series(input: f64) -> f64 {
        let magnitude = input.abs();
        let (mut term, mut sum, mut index) = (magnitude, magnitude, 0.0);
        while term > sum * 1e-17 {
            index += 1.0;
            term *= 2.0 * magnitude * magnitude / (2.0 * index + 1.0);
            sum += term;
        }
        let value = std::f64::consts::FRAC_2_SQRT_PI * (-magnitude * magnitude).exp() * sum;
        if input < 0.0 { -value } else { value }
    }

    #[test]
    fn gelu_matches_the_exact_error_function() {
        assert!((erf_by_series(0.5) - 0.520499877813047).abs() < 1e-15);
        assert!((erf_by_series(-1.0) + 0.842700792949715).abs() < 1e-15);
        assert!((erf_by_series(2.0) - 0.995322265018953).abs() < 1e-15);
        for step in 0..4000 {
            let input = -14.0 + step as f64 * 0.007;
            let series = 0.5 * input * (1.0 + erf_by_series(input * std::f64::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0));
            let exact = if input < -8.0 { 0.0 } else if input > 8.0 { input } else { series };
            let mut values = [input as f32; 3];
            gelu(&mut values);
            assert!((values[2] as f64 - exact).abs() < 3e-7 * input.abs().max(1.0), "{input}: {} vs {exact}", values[2]);
        }
        let mut values = [0.0f32, 1.0, -1.0, 3.0, -10.0];
        gelu(&mut values);
        let expected = [0.0, 0.8413447, -0.15865526, 2.9959502, 0.0];
        for (found, wanted) in values.iter().zip(expected) {
            assert!((found - wanted).abs() < 1e-6, "{found} vs {wanted}");
        }
    }

    #[test]
    fn layer_norm_centers_scales_and_shifts() {
        let norm = LayerNorm { weight: vec![2.0; 16], bias: vec![1.0; 16] };
        let mut row: Vec<f32> = (0..16).map(|index| if index % 2 == 0 { 3.0 } else { 5.0 }).collect();
        norm.apply(&mut row, 1e-12);
        assert!(row.chunks(2).all(|pair| (pair[0] + 1.0).abs() < 1e-6 && (pair[1] - 3.0).abs() < 1e-6), "{row:?}");
    }

    #[test]
    fn reads_a_config_and_refuses_other_activations_and_odd_heads() {
        let text = r#"{"hidden_size": 16, "num_attention_heads": 1, "num_hidden_layers": 1,
            "intermediate_size": 32, "max_position_embeddings": 8, "vocab_size": 10,
            "hidden_act": "gelu", "layer_norm_eps": 1e-12, "id2label": {"1": "B-PER", "0": "O"}}"#;
        let config = Config::parse(text).unwrap();
        assert_eq!(config.labels, vec!["O".to_string(), "B-PER".to_string()]);
        assert_eq!((config.hidden_size, config.attention_heads, config.max_positions), (16, 1, 8));
        assert!(Config::parse(&text.replace("\"gelu\"", "\"relu\"")).is_err());
        assert!(Config::parse(&text.replace("\"num_attention_heads\": 1", "\"num_attention_heads\": 2")).is_err());
    }
}
