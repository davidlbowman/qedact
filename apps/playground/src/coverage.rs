use std::path::Path;

use engine::Model;

const DEFAULT_MODEL: &str = "multilingual-bert-ner-compact";
const MODEL_FILES: [&str; 3] = ["config.json", "vocab.txt", "model.safetensors"];
const FETCH_AND_TRAIN: &str = "make models train";

#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub level: &'static str,
    pub headline: String,
    pub detail: &'static str,
    pub command: Option<&'static str>,
    pub models: Vec<String>,
}

fn is_present(models_folder: &str, path: &str) -> bool {
    let folder = Path::new(models_folder).join(path);
    MODEL_FILES.iter().all(|file| folder.join(file).is_file())
}

pub fn present_models(wanted: &[Model], models_folder: &str) -> Vec<Model> {
    wanted.iter().filter(|model| is_present(models_folder, &model.path)).cloned().collect()
}

pub fn describe(models: &[Model]) -> Coverage {
    let names: Vec<String> = models.iter().map(|model| model.name.clone()).collect();
    let (level, headline, detail, command) = if names.is_empty() {
        (
            "patterns",
            "Pattern rules only: no language models are loaded.",
            "Emails, phone numbers, record numbers and values with a telling label are found. Most names and places written in a sentence are missed, and so are some dates. This setup is far weaker than qedact's default, and its accuracy hasn't been measured.",
            Some(FETCH_AND_TRAIN),
        )
    } else if names.iter().any(|name| name == DEFAULT_MODEL) {
        (
            "full",
            "The full default is loaded: pattern rules and the language model.",
            "On our synthetic test set, 0.6% of sensitive values still leaked, with 125 false alarms per 1,000 texts.",
            None,
        )
    } else {
        (
            "partial",
            "Pattern rules and a language model that isn't qedact's default.",
            "Its accuracy with this model hasn't been measured. qedact's default leaked 0.6% of sensitive values on our synthetic test set.",
            Some(FETCH_AND_TRAIN),
        )
    };
    Coverage { level, headline: headline.to_string(), detail, command, models: names }
}
