use cli::{fail, read_file, workspace_path, Flags};

const USAGE: &str = "make_student: writes a smaller model that starts from some of a teacher's encoder layers.

make_student --teacher DIR --out DIR --layers N,N,... [--new-label NAME ...]

  --teacher DIR      the model to cut down: config.json, vocab.txt, model.safetensors
  --out DIR          where the untrained student goes
  --layers N,N,...   the teacher's encoder layers to keep, from 0, in order
  --new-label NAME   add B-NAME and I-NAME to what the student can say; repeat";

fn main() {
    let mut flags = Flags::new(USAGE);
    let (mut teacher, mut out, mut layers, mut new_labels) = (String::new(), String::new(), Vec::new(), Vec::new());
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--teacher" => teacher = workspace_path(&flags.value(&flag)),
            "--out" => out = workspace_path(&flags.value(&flag)),
            "--layers" => {
                let list = flags.value(&flag);
                layers = list.split(',').map(|layer| layer.trim().parse::<usize>().unwrap_or_else(|_| fail(&format!("--layers takes numbers, not {list}")))).collect();
            }
            "--new-label" => new_labels.push(flags.value(&flag)),
            _ => flags.unknown(&flag),
        }
    }
    if teacher.is_empty() || out.is_empty() || layers.is_empty() {
        fail(USAGE);
    }
    let config = ner::Config::parse(&read_file(&format!("{teacher}/config.json"))).unwrap_or_else(|error| fail(&error));
    let tensors = ner::Tensors::read(&format!("{teacher}/model.safetensors")).unwrap_or_else(|error| fail(&error));
    let student = train::make_student(&tensors, &config, &layers, &new_labels).unwrap_or_else(|error| fail(&error));
    std::fs::create_dir_all(&out).unwrap_or_else(|error| fail(&format!("{out}: {error}")));
    std::fs::copy(format!("{teacher}/vocab.txt"), format!("{out}/vocab.txt")).unwrap_or_else(|error| fail(&format!("vocab.txt: {error}")));
    std::fs::write(format!("{out}/config.json"), student.config).unwrap_or_else(|error| fail(&format!("config.json: {error}")));
    let named: Vec<(&str, Vec<usize>, &[f32])> = student.tensors.iter().map(|(name, shape, values)| (name.as_str(), shape.clone(), values.as_slice())).collect();
    ner::write_safetensors(&format!("{out}/model.safetensors"), &named).unwrap_or_else(|error| fail(&error));
    println!("{} layers in {out}", layers.len());
}
