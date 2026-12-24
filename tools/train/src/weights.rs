use ner::{Config, Tensors};
use std::ops::Range;

pub struct Dense {
    pub weight: Range<usize>,
    pub bias: Range<usize>,
    pub outputs: usize,
    pub inputs: usize,
}

pub struct Norm {
    pub weight: Range<usize>,
    pub bias: Range<usize>,
}

pub struct Layer {
    pub query: Dense,
    pub key: Dense,
    pub value: Dense,
    pub attention_output: Dense,
    pub attention_norm: Norm,
    pub intermediate: Dense,
    pub output: Dense,
    pub output_norm: Norm,
}

pub struct Entry {
    pub name: String,
    pub shape: Vec<usize>,
    pub range: Range<usize>,
    pub decays: bool,
    pub trainable: bool,
}

pub struct Layout {
    pub hidden_size: usize,
    pub attention_heads: usize,
    pub max_positions: usize,
    pub vocabulary_size: usize,
    pub label_count: usize,
    pub layer_norm_epsilon: f32,
    pub token_types: usize,
    pub position_embeddings: Range<usize>,
    pub token_type_embeddings: Range<usize>,
    pub embedding_norm: Norm,
    pub layers: Vec<Layer>,
    pub classifier: Dense,
    pub entries: Vec<Entry>,
    pub parameter_count: usize,
    pub first_trained_layer: usize,
}

pub const WORD_EMBEDDINGS: &str = "bert.embeddings.word_embeddings.weight";
pub const LAYER_PREFIX: &str = "bert.encoder.layer.";
const TOKEN_TYPE_EMBEDDINGS: &str = "bert.embeddings.token_type_embeddings.weight";

struct Allocator {
    entries: Vec<Entry>,
    next: usize,
}

impl Allocator {
    fn tensor(&mut self, name: String, shape: Vec<usize>, decays: bool) -> Range<usize> {
        let range = self.next..self.next + shape.iter().product::<usize>();
        self.next = range.end;
        self.entries.push(Entry { name, shape, range: range.clone(), decays, trainable: true });
        range
    }

    fn dense(&mut self, prefix: &str, outputs: usize, inputs: usize) -> Dense {
        let weight = self.tensor(format!("{prefix}.weight"), vec![outputs, inputs], true);
        let bias = self.tensor(format!("{prefix}.bias"), vec![outputs], false);
        Dense { weight, bias, outputs, inputs }
    }

    fn norm(&mut self, prefix: &str, hidden: usize) -> Norm {
        let weight = self.tensor(format!("{prefix}.weight"), vec![hidden], false);
        let bias = self.tensor(format!("{prefix}.bias"), vec![hidden], false);
        Norm { weight, bias }
    }
}

impl Layout {
    pub fn of_tensors(tensors: &Tensors, config: &Config) -> Layout {
        let token_types = if tensors.floats(TOKEN_TYPE_EMBEDDINGS, &[2, config.hidden_size]).is_ok() { 2 } else { 1 };
        Layout::new(config, token_types)
    }

    pub fn new(config: &Config, token_types: usize) -> Layout {
        let (hidden, intermediate) = (config.hidden_size, config.intermediate_size);
        let mut allocator = Allocator { entries: Vec::new(), next: 0 };
        let position_embeddings = allocator.tensor("bert.embeddings.position_embeddings.weight".to_string(), vec![config.max_positions, hidden], false);
        let token_type_embeddings = allocator.tensor(TOKEN_TYPE_EMBEDDINGS.to_string(), vec![token_types, hidden], false);
        let embedding_norm = allocator.norm("bert.embeddings.LayerNorm", hidden);
        let layers = (0..config.layer_count)
            .map(|index| {
                let prefix = format!("{LAYER_PREFIX}{index}");
                Layer {
                    query: allocator.dense(&format!("{prefix}.attention.self.query"), hidden, hidden),
                    key: allocator.dense(&format!("{prefix}.attention.self.key"), hidden, hidden),
                    value: allocator.dense(&format!("{prefix}.attention.self.value"), hidden, hidden),
                    attention_output: allocator.dense(&format!("{prefix}.attention.output.dense"), hidden, hidden),
                    attention_norm: allocator.norm(&format!("{prefix}.attention.output.LayerNorm"), hidden),
                    intermediate: allocator.dense(&format!("{prefix}.intermediate.dense"), intermediate, hidden),
                    output: allocator.dense(&format!("{prefix}.output.dense"), hidden, intermediate),
                    output_norm: allocator.norm(&format!("{prefix}.output.LayerNorm"), hidden),
                }
            })
            .collect();
        let classifier = allocator.dense("classifier", config.labels.len(), hidden);
        Layout {
            hidden_size: hidden,
            attention_heads: config.attention_heads,
            max_positions: config.max_positions,
            vocabulary_size: config.vocabulary_size,
            label_count: config.labels.len(),
            layer_norm_epsilon: config.layer_norm_epsilon,
            token_types,
            position_embeddings,
            token_type_embeddings,
            embedding_norm,
            layers,
            classifier,
            parameter_count: allocator.next,
            entries: allocator.entries,
            first_trained_layer: 0,
        }
    }

    pub fn freeze_layers_below(&mut self, first_trained_layer: usize) {
        self.first_trained_layer = first_trained_layer.min(self.layers.len());
        if self.first_trained_layer == 0 {
            return;
        }
        let frozen_prefixes: Vec<String> = (0..self.first_trained_layer).map(|index| format!("{LAYER_PREFIX}{index}.")).collect();
        for entry in &mut self.entries {
            let is_embedding = entry.name.starts_with("bert.embeddings.");
            let is_frozen_layer = frozen_prefixes.iter().any(|prefix| entry.name.starts_with(prefix.as_str()));
            entry.trainable = !(is_embedding || is_frozen_layer);
        }
    }

    pub fn trained_parameter_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.trainable).map(|entry| entry.range.len()).sum()
    }

    pub fn head_size(&self) -> usize {
        self.hidden_size / self.attention_heads
    }
}

pub struct Weights {
    pub layout: Layout,
    pub word_embeddings: Vec<f32>,
    pub parameters: Vec<f32>,
}

impl Weights {
    pub fn load(tensors: &Tensors, config: &Config) -> Result<Weights, String> {
        let layout = Layout::of_tensors(tensors, config);
        let mut parameters = vec![0.0f32; layout.parameter_count];
        for entry in &layout.entries {
            parameters[entry.range.clone()].copy_from_slice(&tensors.floats(&entry.name, &entry.shape)?);
        }
        let word_embeddings = tensors.floats(WORD_EMBEDDINGS, &[config.vocabulary_size, config.hidden_size])?;
        Ok(Weights { layout, word_embeddings, parameters })
    }

    pub fn named_tensors(&self) -> Vec<(&str, Vec<usize>, &[f32])> {
        let mut named = vec![(WORD_EMBEDDINGS, vec![self.layout.vocabulary_size, self.layout.hidden_size], self.word_embeddings.as_slice())];
        for entry in &self.layout.entries {
            named.push((entry.name.as_str(), entry.shape.clone(), &self.parameters[entry.range.clone()]));
        }
        named
    }
}
