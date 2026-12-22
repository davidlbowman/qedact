use crate::linear::{Linear, Precision, PANEL_WIDTH, TILE_ROWS};
use crate::parallel::{self, positive_env_or, Team};
use crate::safetensors::Tensors;
use std::simd::{cmp::SimdPartialOrd, f32x8, num::SimdFloat, Select, StdFloat};

const DEFAULT_TOKENS_PER_TEAM: usize = 16;
const MOST_ROWS_PER_PASS: usize = 512;
const DEFAULT_MOST_TEAM_MEMBERS: usize = 4;
const HEAD_SIZE_MULTIPLE: usize = 16;
const LANES: usize = 8;
const DEFAULT_LAYER_NORM_EPS: f64 = 1e-12;

fn most_team_members() -> usize {
    positive_env_or("NER_TEAM", DEFAULT_MOST_TEAM_MEMBERS)
}

fn tokens_per_team() -> usize {
    positive_env_or("NER_GROUP_ROWS", DEFAULT_TOKENS_PER_TEAM)
}

pub struct Config {
    pub hidden_size: usize,
    pub attention_heads: usize,
    pub layer_count: usize,
    pub intermediate_size: usize,
    pub max_positions: usize,
    pub vocabulary_size: usize,
    pub layer_norm_eps: f32,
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
            layer_norm_eps: value.get("layer_norm_eps").and_then(json::Value::as_f64).unwrap_or(DEFAULT_LAYER_NORM_EPS) as f32,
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
    word_embeddings: Vec<f32>,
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
        let tensor = |name: &str, shape: &[usize]| tensors.floats(name, shape);
        let layer_norm = |prefix: &str| -> Result<LayerNorm, String> {
            Ok(LayerNorm { weight: tensor(&format!("{prefix}.weight"), &[hidden])?, bias: tensor(&format!("{prefix}.bias"), &[hidden])? })
        };
        let linear = |prefix: &str, outputs: usize, inputs: usize| -> Result<Linear, String> {
            let weight = tensor(&format!("{prefix}.weight"), &[outputs, inputs])?;
            Ok(Linear::with_precision(&weight, &tensor(&format!("{prefix}.bias"), &[outputs])?, outputs, inputs, precision))
        };
        let layers = parallel::map(config.layer_count, threads, &|index| -> Result<EncoderLayer, String> {
            let prefix = format!("bert.encoder.layer.{index}");
            let mut projections = Vec::new();
            for projection in ["query", "key", "value"] {
                let at = format!("{prefix}.attention.self.{projection}");
                projections.push((tensor(&format!("{at}.weight"), &[hidden, hidden])?, tensor(&format!("{at}.bias"), &[hidden])?));
            }
            let head_size = config.head_size();
            let (mut weight, mut bias) = (Vec::with_capacity(3 * hidden * hidden), Vec::with_capacity(3 * hidden));
            for head in 0..config.attention_heads {
                for (projection_weight, projection_bias) in &projections {
                    weight.extend_from_slice(&projection_weight[head * head_size * hidden..(head + 1) * head_size * hidden]);
                    bias.extend_from_slice(&projection_bias[head * head_size..(head + 1) * head_size]);
                }
            }
            Ok(EncoderLayer {
                queries_keys_values_by_head: Linear::with_precision(&weight, &bias, 3 * hidden, hidden, precision),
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
            word_embeddings: tensor("bert.embeddings.word_embeddings.weight", &[config.vocabulary_size, hidden])?,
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

    pub fn logits(&self, sequences: &[Vec<u32>], threads: usize) -> Vec<Vec<f32>> {
        let threads = threads.max(1);
        let total_tokens: usize = sequences.iter().map(Vec::len).sum();
        let team_count = (total_tokens / tokens_per_team()).max(threads.div_ceil(most_team_members())).clamp(1, threads).min(sequences.len().max(1));
        let teams = balance_longest_first(sequences, team_count);
        let logits_by_team = parallel::map(team_count, team_count, &|team| {
            let extra_thread = if team < threads % team_count { 1 } else { 0 };
            let members = (threads / team_count + extra_thread).clamp(1, most_team_members());
            let mut logits = Vec::new();
            let mut pass: Vec<Vec<u32>> = Vec::new();
            for &i in &teams[team] {
                let pass_rows: usize = pass.iter().map(Vec::len).sum();
                if pass_rows + sequences[i].len() > MOST_ROWS_PER_PASS && !pass.is_empty() {
                    logits.extend(self.logits_in_one_pass(&pass, members));
                    pass.clear();
                }
                pass.push(sequences[i].clone());
            }
            logits.extend(self.logits_in_one_pass(&pass, members));
            logits
        });
        let mut logits = vec![Vec::new(); sequences.len()];
        for (team, team_logits) in teams.iter().zip(logits_by_team) {
            for (&i, sequence_logits) in team.iter().zip(team_logits) {
                logits[i] = sequence_logits;
            }
        }
        logits
    }

    fn logits_in_one_pass(&self, sequences: &[Vec<u32>], members: usize) -> Vec<Vec<f32>> {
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
        let members = members.min((total.div_ceil(TILE_ROWS) * (hidden / PANEL_WIDTH)).max(1));
        let x = parallel::run_team(members, &|team: &Team| {
            let mut x = Vec::with_capacity(total * hidden);
            for &(id, position) in &rows {
                let word = &self.word_embeddings[id * hidden..(id + 1) * hidden];
                let place = &self.position_embeddings[position * hidden..(position + 1) * hidden];
                x.extend((0..hidden).map(|i| (word[i] + self.token_type_embedding[i]) + place[i]));
            }
            for row in x.chunks_mut(hidden) {
                self.embedding_norm.apply(row, self.config.layer_norm_eps);
            }
            for layer in &self.layers {
                x = self.encoder_layer(layer, &x, &spans, team);
            }
            x
        });
        let logits = self.classifier.apply(&x, total);
        let label_count = self.config.labels.len();
        spans.iter().map(|&(start, length)| logits[start * label_count..(start + length) * label_count].to_vec()).collect()
    }

    fn encoder_layer(&self, layer: &EncoderLayer, x: &[f32], spans: &[(usize, usize)], team: &Team) -> Vec<f32> {
        let total = x.len() / self.config.hidden_size;
        let projection = &layer.queries_keys_values_by_head;
        let queries_keys_values = team.gather(|member, members| projection.part(x, total, member, members, &|_| {}), |parts| projection.join(parts, total));
        let context = team.gather(
            |member, members| self.attention_part(&queries_keys_values, spans, member, members),
            |parts| self.join_attention_parts(parts, spans, total),
        );
        let attended = self.dense_add_norm(team, &layer.attention_output, &context, x, &layer.attention_norm);
        let intermediate = &layer.intermediate;
        let activated = team.gather(|member, members| intermediate.part(&attended, total, member, members, &|part| gelu(part)), |parts| intermediate.join(parts, total));
        self.dense_add_norm(team, &layer.output, &activated, &attended, &layer.output_norm)
    }

    fn dense_add_norm(&self, team: &Team, dense: &Linear, input: &[f32], residual: &[f32], norm: &LayerNorm) -> Vec<f32> {
        let hidden = self.config.hidden_size;
        let total = residual.len() / hidden;
        let mut y = team.gather(|member, members| dense.part(input, total, member, members, &|_| {}), |parts| dense.join(parts, total));
        for (row, residual_row) in y.chunks_mut(hidden).zip(residual.chunks(hidden)) {
            for (value, residual_value) in row.iter_mut().zip(residual_row) {
                *value += residual_value;
            }
            norm.apply(row, self.config.layer_norm_eps);
        }
        y
    }

    fn attention_part(&self, queries_keys_values: &[f32], spans: &[(usize, usize)], member: usize, members: usize) -> Vec<f32> {
        let head_size = self.config.head_size();
        let row_width = 3 * self.config.hidden_size;
        let mut part = Vec::new();
        if spans.is_empty() {
            return part;
        }
        for item in parallel::share(self.config.attention_heads * spans.len(), member, members) {
            let (head, span) = (item / spans.len(), spans[item % spans.len()]);
            part.extend(head_attention(queries_keys_values, row_width, head * 3 * head_size, head_size, span));
        }
        part
    }

    fn join_attention_parts(&self, parts: &[&[f32]], spans: &[(usize, usize)], total: usize) -> Vec<f32> {
        let (hidden, head_size) = (self.config.hidden_size, self.config.head_size());
        let mut context = vec![0.0f32; total * hidden];
        if spans.is_empty() {
            return context;
        }
        for (member, part) in parts.iter().enumerate() {
            let mut read = 0;
            for item in parallel::share(self.config.attention_heads * spans.len(), member, parts.len()) {
                let (head, (start, length)) = (item / spans.len(), spans[item % spans.len()]);
                for i in 0..length {
                    let row = (start + i) * hidden + head * head_size;
                    context[row..row + head_size].copy_from_slice(&part[read..read + head_size]);
                    read += head_size;
                }
            }
        }
        context
    }
}

fn balance_longest_first(sequences: &[Vec<u32>], team_count: usize) -> Vec<Vec<usize>> {
    let mut longest_first: Vec<usize> = (0..sequences.len()).collect();
    longest_first.sort_by_key(|&i| std::cmp::Reverse(sequences[i].len()));
    let mut teams = vec![(0, Vec::new()); team_count];
    for i in longest_first {
        let lightest = (0..team_count).min_by_key(|&team| teams[team].0).unwrap_or(0);
        teams[lightest].0 += sequences[i].len();
        teams[lightest].1.push(i);
    }
    teams.into_iter().map(|(_, members)| members).collect()
}

fn head_attention(queries_keys_values: &[f32], row_width: usize, column: usize, head_size: usize, (start, length): (usize, usize)) -> Vec<f32> {
    const QUERY: usize = 0;
    const KEY: usize = 1;
    const VALUE: usize = 2;
    let vector = |row: usize, which: usize| {
        let from = (start + row) * row_width + column + which * head_size;
        &queries_keys_values[from..from + head_size]
    };
    let scale = 1.0 / (head_size as f32).sqrt();
    let mut scores = vec![0.0f32; length];
    let mut attended = vec![0.0f32; length * head_size];
    for i in 0..length {
        let query = vector(i, QUERY);
        for j in 0..length {
            scores[j] = dot(query, vector(j, KEY)) * scale;
        }
        softmax(&mut scores);
        let row = &mut attended[i * head_size..(i + 1) * head_size];
        for j in 0..length {
            let weight = f32x8::splat(scores[j]);
            let value = vector(j, VALUE);
            for lane in (0..head_size).step_by(LANES) {
                let sum = weight.mul_add(f32x8::from_slice(&value[lane..lane + LANES]), f32x8::from_slice(&row[lane..lane + LANES]));
                sum.copy_to_slice(&mut row[lane..lane + LANES]);
            }
        }
    }
    attended
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = f32x8::splat(0.0);
    for lane in (0..a.len()).step_by(LANES) {
        sum = f32x8::from_slice(&a[lane..lane + LANES]).mul_add(f32x8::from_slice(&b[lane..lane + LANES]), sum);
    }
    sum.reduce_sum()
}

pub fn softmax(values: &mut [f32]) {
    let max = values.iter().fold(f32::NEG_INFINITY, |max, &value| max.max(value));
    let mut sum = 0.0f32;
    for value in values.iter_mut() {
        *value = (*value - max).exp();
        sum += *value;
    }
    for value in values.iter_mut() {
        *value /= sum;
    }
}

impl LayerNorm {
    fn apply(&self, row: &mut [f32], eps: f32) {
        let count = row.len() as f64;
        let mean = row.iter().map(|&value| value as f64).sum::<f64>() / count;
        let variance = row.iter().map(|&value| (value as f64 - mean) * (value as f64 - mean)).sum::<f64>() / count;
        let scale = 1.0 / (variance + eps as f64).sqrt();
        for i in 0..row.len() {
            row[i] = ((row[i] as f64 - mean) * scale) as f32 * self.weight[i] + self.bias[i];
        }
    }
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
    let mut i = 0;
    while i < whole_lanes {
        function(f32x8::from_slice(&values[i..i + LANES])).copy_to_slice(&mut values[i..i + LANES]);
        i += LANES;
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

fn gelu_lanes(x: f32x8) -> f32x8 {
    x * normal_cdf_lanes(x)
}

fn normal_cdf_lanes(x: f32x8) -> f32x8 {
    let z = x.abs() * f32x8::splat(std::f32::consts::FRAC_1_SQRT_2);
    let one = f32x8::splat(1.0);
    let t = one / (one + f32x8::splat(0.5) * z);
    let coefficients = NUMERICAL_RECIPES_ERFC_COEFFICIENTS;
    let mut polynomial = f32x8::splat(coefficients[9]);
    for k in (0..9).rev() {
        polynomial = polynomial.mul_add(t, f32x8::splat(coefficients[k]));
    }
    let erfc_of_z = t * (polynomial - z * z).exp();
    let half_erfc = f32x8::splat(0.5) * erfc_of_z;
    x.simd_ge(f32x8::splat(0.0)).select(one - half_erfc, half_erfc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn erf_by_series(x: f64) -> f64 {
        let a = x.abs();
        let (mut term, mut sum, mut n) = (a, a, 0.0);
        while term > sum * 1e-17 {
            n += 1.0;
            term *= 2.0 * a * a / (2.0 * n + 1.0);
            sum += term;
        }
        let value = std::f64::consts::FRAC_2_SQRT_PI * (-a * a).exp() * sum;
        if x < 0.0 { -value } else { value }
    }

    #[test]
    fn gelu_matches_the_exact_error_function() {
        assert!((erf_by_series(0.5) - 0.520499877813047).abs() < 1e-15);
        assert!((erf_by_series(-1.0) + 0.842700792949715).abs() < 1e-15);
        assert!((erf_by_series(2.0) - 0.995322265018953).abs() < 1e-15);
        for k in 0..4000 {
            let x = -14.0 + k as f64 * 0.007;
            let series = 0.5 * x * (1.0 + erf_by_series(x * std::f64::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0));
            let exact = if x < -8.0 { 0.0 } else if x > 8.0 { x } else { series };
            let mut values = [x as f32; 3];
            gelu(&mut values);
            assert!((values[2] as f64 - exact).abs() < 3e-7 * x.abs().max(1.0), "{x}: {} vs {exact}", values[2]);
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
        let norm = LayerNorm { weight: vec![2.0, 2.0], bias: vec![1.0, 1.0] };
        let mut row = [3.0f32, 5.0];
        norm.apply(&mut row, 1e-12);
        assert!((row[0] + 1.0).abs() < 1e-6 && (row[1] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn softmax_sums_to_one() {
        let mut values = [1.0f32, 2.0, 3.0];
        softmax(&mut values);
        assert!((values.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((values[2] - 0.66524096).abs() < 1e-6);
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
