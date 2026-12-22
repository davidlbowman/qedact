use std::path::Path;

use engine::Model;

const CLINICAL: &str = "stanford-deidentifier-base";
const TUNED: &str = "multilingual-bert-ner-telemetry";
const UNTUNED: &str = "multilingual-bert-ner-hrl";
const MODEL_FILES: [&str; 3] = ["config.json", "vocab.txt", "model.safetensors"];
const FETCH_AND_TRAIN: &str = "make models train";
const TRAIN: &str = "make train";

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
    let mut present = Vec::new();
    for model in wanted {
        if is_present(models_folder, &model.path) {
            present.push(model.clone());
        } else if model.path == TUNED && is_present(models_folder, UNTUNED) {
            present.push(Model { name: UNTUNED.to_string(), path: UNTUNED.to_string(), ..model.clone() });
        }
    }
    present
}

pub fn describe(models: &[Model]) -> Coverage {
    let names: Vec<String> = models.iter().map(|model| model.name.clone()).collect();
    let has = |name: &str| names.iter().any(|loaded| loaded == name);
    let (level, headline, detail, command) = if names.is_empty() {
        (
            "patterns",
            "Pattern rules only: no language models are loaded.",
            "Emails, phone numbers, record numbers and values with a telling label are found. Most names and places written in a sentence are missed, and so are some dates. This setup is far weaker than qedact's default, and its accuracy hasn't been measured.",
            Some(FETCH_AND_TRAIN),
        )
    } else if has(CLINICAL) && has(TUNED) {
        (
            "full",
            "The full default set is loaded: pattern rules and both language models.",
            "On our synthetic test set, 1.9% of sensitive values still leaked, with 297 false alarms per 1,000 texts.",
            None,
        )
    } else if has(CLINICAL) && has(UNTUNED) {
        (
            "untuned",
            "Pattern rules and two language models, one of them not yet tuned.",
            "On our synthetic test set this setup leaked 3.1% of sensitive values, and 10.4% of names in non-Latin scripts. The default, with the tuned model, leaked 1.9% and none.",
            Some(TRAIN),
        )
    } else {
        (
            "partial",
            "Pattern rules and only some of the default language models.",
            "Expect more missed names, places and dates than with qedact's default, which leaked 1.9% of sensitive values on our synthetic test set.",
            Some(FETCH_AND_TRAIN),
        )
    };
    Coverage { level, headline: headline.to_string(), detail, command, models: names }
}
