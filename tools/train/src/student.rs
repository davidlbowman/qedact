use crate::weights::WORD_EMBEDDINGS;
use ner::{Config, Tensors};

const LAYER_PREFIX: &str = "bert.encoder.layer.";
const CLASSIFIER_WEIGHT: &str = "classifier.weight";
const CLASSIFIER_BIAS: &str = "classifier.bias";

pub struct Student {
    pub config: String,
    pub tensors: Vec<(String, Vec<usize>, Vec<f32>)>,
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
    let token_types = if tensors.floats("bert.embeddings.token_type_embeddings.weight", &[2, teacher.hidden_size]).is_ok() { 2 } else { 1 };
    let layout = crate::weights::Layout::new(&shape_config, token_types);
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
    fn a_students_layer_takes_its_name_from_the_teachers() {
        assert_eq!(teacher_name("bert.encoder.layer.1.output.dense.weight", &[0, 7]).unwrap(), "bert.encoder.layer.7.output.dense.weight");
        assert_eq!(teacher_name("classifier.bias", &[0]).unwrap(), "classifier.bias");
    }
}
