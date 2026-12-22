use crate::weights::{Layout, WORD_EMBEDDINGS};
use ner::{Config, Tensors};

const LAYER_PREFIX: &str = "bert.encoder.layer.";
const CLASSIFIER_WEIGHT: &str = "classifier.weight";
const CLASSIFIER_BIAS: &str = "classifier.bias";

pub type NamedTensor = (String, Vec<usize>, Vec<f32>);

pub struct Student {
    pub config: String,
    pub tensors: Vec<NamedTensor>,
}

pub fn write_tensors(path: &str, tensors: &[NamedTensor]) -> Result<(), String> {
    let borrowed: Vec<(&str, Vec<usize>, &[f32])> = tensors.iter().map(|(name, shape, values)| (name.as_str(), shape.clone(), values.as_slice())).collect();
    ner::write_safetensors(path, &borrowed)
}

fn layout_of(tensors: &Tensors, config: &Config) -> Layout {
    let token_types = if tensors.floats("bert.embeddings.token_type_embeddings.weight", &[2, config.hidden_size]).is_ok() { 2 } else { 1 };
    Layout::new(config, token_types)
}

pub fn average_models(models: &[Tensors], config: &Config) -> Result<Vec<NamedTensor>, String> {
    let first = models.first().ok_or("there is no model to average")?;
    let mut shapes = vec![(WORD_EMBEDDINGS.to_string(), vec![config.vocabulary_size, config.hidden_size])];
    shapes.extend(layout_of(first, config).entries.iter().map(|entry| (entry.name.clone(), entry.shape.clone())));
    shapes
        .into_iter()
        .map(|(name, shape)| {
            let of_each = models.iter().map(|model| model.floats(&name, &shape)).collect::<Result<Vec<_>, _>>()?;
            Ok((name, shape, mean_of_each_value(&of_each)))
        })
        .collect()
}

fn mean_of_each_value(rows: &[Vec<f32>]) -> Vec<f32> {
    (0..rows[0].len()).map(|index| (rows.iter().map(|row| row[index] as f64).sum::<f64>() / rows.len() as f64) as f32).collect()
}

pub fn make_student(tensors: &Tensors, teacher: &Config, kept_layers: &[usize], new_labels: &[String]) -> Result<Student, String> {
    if kept_layers.is_empty() || kept_layers.iter().any(|&layer| layer >= teacher.layer_count) {
        return Err(format!("the teacher has layers 0 to {}", teacher.layer_count - 1));
    }
    let mut labels = teacher.labels.clone();
    for label in new_labels {
        labels.extend([format!("B-{label}"), format!("I-{label}")]);
    }
    let config_text = config_json(teacher, kept_layers.len(), &labels);
    let shape_config = Config::parse(&config_text)?;
    let layout = layout_of(tensors, &shape_config);
    let hidden = teacher.hidden_size;
    let mut named = vec![(WORD_EMBEDDINGS.to_string(), vec![teacher.vocabulary_size, hidden], tensors.floats(WORD_EMBEDDINGS, &[teacher.vocabulary_size, hidden])?)];
    for entry in &layout.entries {
        let values = if entry.name == CLASSIFIER_WEIGHT || entry.name == CLASSIFIER_BIAS {
            let mut teacher_shape = entry.shape.clone();
            teacher_shape[0] = teacher.labels.len();
            let mut values = tensors.floats(&entry.name, &teacher_shape)?;
            values.resize(entry.range.len(), 0.0);
            values
        } else {
            tensors.floats(&teacher_name(&entry.name, kept_layers)?, &entry.shape)?
        };
        named.push((entry.name.clone(), entry.shape.clone(), values));
    }
    Ok(Student { config: config_text, tensors: named })
}

fn teacher_name(name: &str, kept_layers: &[usize]) -> Result<String, String> {
    let Some(rest) = name.strip_prefix(LAYER_PREFIX) else { return Ok(name.to_string()) };
    let (layer, tensor) = rest.split_once('.').ok_or(format!("{name} names no layer"))?;
    let layer: usize = layer.parse().map_err(|_| format!("{name} names no layer"))?;
    Ok(format!("{LAYER_PREFIX}{}.{tensor}", kept_layers[layer]))
}

fn config_json(config: &Config, layer_count: usize, labels: &[String]) -> String {
    let mut names = String::new();
    for (index, label) in labels.iter().enumerate() {
        if index > 0 {
            names.push(',');
        }
        names.push_str(&format!("\"{index}\":"));
        json::write_string(&mut names, label);
    }
    format!(
        "{{\"model_type\":\"bert\",\"hidden_act\":\"gelu\",\"hidden_size\":{},\"num_attention_heads\":{},\"num_hidden_layers\":{layer_count},\"intermediate_size\":{},\"max_position_embeddings\":{},\"vocab_size\":{},\"layer_norm_eps\":{:e},\"id2label\":{{{names}}}}}\n",
        config.hidden_size, config.attention_heads, config.intermediate_size, config.max_positions, config.vocabulary_size, config.layer_norm_eps
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_students_config_reads_back_with_its_layers_and_labels() {
        let teacher = Config {
            hidden_size: 32,
            attention_heads: 2,
            layer_count: 12,
            intermediate_size: 64,
            max_positions: 16,
            vocabulary_size: 20,
            layer_norm_eps: 1e-12,
            labels: vec!["O".to_string(), "B-PER".to_string()],
        };
        let config = Config::parse(&config_json(&teacher, 3, &["O".to_string(), "B-PER".to_string(), "B-ID".to_string()])).unwrap();
        assert_eq!((config.layer_count, config.labels.len(), config.layer_norm_eps), (3, 3, 1e-12));
    }

    #[test]
    fn an_average_takes_each_value_from_every_model() {
        assert_eq!(mean_of_each_value(&[vec![1.0, -2.0], vec![3.0, 0.0]]), [2.0, -1.0]);
        assert_eq!(mean_of_each_value(&[vec![0.1, 7.0]]), [0.1, 7.0]);
    }

    #[test]
    fn a_students_layer_takes_its_name_from_the_teachers() {
        assert_eq!(teacher_name("bert.encoder.layer.1.output.dense.weight", &[0, 7]).unwrap(), "bert.encoder.layer.7.output.dense.weight");
        assert_eq!(teacher_name("classifier.bias", &[0]).unwrap(), "classifier.bias");
    }
}
