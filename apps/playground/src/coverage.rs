use std::path::Path;

use engine::Model;

const DEFAULT_MODEL: &str = "multilingual-bert-ner-compact";
const MODEL_FILES: [&str; 3] = ["config.json", "vocab.txt", "model.safetensors"];
const FETCH_MODEL: &str = "make download";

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
            Some(FETCH_MODEL),
        )
    } else if names.iter().any(|name| name == DEFAULT_MODEL) {
        (
            "full",
            "The full default is loaded: pattern rules and the language model.",
            "Expect it to miss some: on six test sets made by other people, 4% to 22% of sensitive values leaked at first try. It also flags harmless text.",
            None,
        )
    } else {
        (
            "partial",
            "Pattern rules and a language model that isn't qedact's default.",
            "Its accuracy with this model hasn't been measured. Even qedact's default leaked 4% to 22% of sensitive values at first try on six test sets made by other people.",
            Some(FETCH_MODEL),
        )
    };
    Coverage { level, headline: headline.to_string(), detail, command, models: names }
}
