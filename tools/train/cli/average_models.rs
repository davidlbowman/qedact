use cli::{fail, read_file, workspace_path, Flags};

const USAGE: &str = "average_models: writes a model whose weights are the mean of others that were trained from the same start.

average_models --model DIR --model DIR ... --out DIR

  --model DIR  a model to include: config.json, vocab.txt, model.safetensors; repeat
  --out DIR    where the average goes";

fn main() {
    let mut flags = Flags::new(USAGE);
    let (mut folders, mut out) = (Vec::new(), String::new());
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--model" => folders.push(workspace_path(&flags.value(&flag))),
            "--out" => out = workspace_path(&flags.value(&flag)),
            _ => flags.unknown(&flag),
        }
    }
    if folders.len() < 2 || out.is_empty() {
        fail(USAGE);
    }
    let shared = |name: &str| {
        let text = read_file(&format!("{}/{name}", folders[0]));
        if folders.iter().any(|folder| read_file(&format!("{folder}/{name}")) != text) {
            fail(&format!("the models differ in {name}"));
        }
        text
    };
    let (config_text, vocabulary) = (shared("config.json"), shared("vocab.txt"));
    let config = ner::Config::parse(&config_text).unwrap_or_else(|error| fail(&error));
    let models: Vec<ner::Tensors> =
        folders.iter().map(|folder| ner::Tensors::read(&format!("{folder}/model.safetensors")).unwrap_or_else(|error| fail(&error))).collect();
    let average = train::average_models(&models, &config).unwrap_or_else(|error| fail(&error));
    std::fs::create_dir_all(&out).unwrap_or_else(|error| fail(&format!("{out}: {error}")));
    for (name, text) in [("config.json", &config_text), ("vocab.txt", &vocabulary)] {
        std::fs::write(format!("{out}/{name}"), text).unwrap_or_else(|error| fail(&format!("{name}: {error}")));
    }
    train::write_tensors(&format!("{out}/model.safetensors"), &average).unwrap_or_else(|error| fail(&error));
    println!("the average of {} models in {out}", folders.len());
}
