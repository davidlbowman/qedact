use cli::{fail, read_file, Flags};
use std::io::Write;
use trainset::Stage;

const USAGE: &str = "make_trainset: writes synthetic labeled telemetry for fine-tuning, disjoint from tools/eval.

make_trainset --out FILE [--count N] [--seed N] [--id-prefix TEXT] [--vocabulary FILE] [--stage names|styles|forms]

  --out FILE        where the JSON lines go
  --count N         examples (40000)
  --seed N          the generator's seed (1)
  --id-prefix TEXT  the start of each example's id (train)
  --vocabulary FILE a model's vocab.txt: write unlabeled text made of its words, for label_with_teachers
  --stage STAGE     names: the first stage's text; styles (the default): also whole texts in one case, other languages,
                    and secrets; forms: styles, and records, tables and code around people and secrets";

fn main() {
    let mut flags = Flags::new(USAGE);
    let mut vocabulary = None;
    let mut stage = Stage::Styles;
    let (mut out, mut count, mut seed, mut id_prefix) = (String::new(), 40000usize, 1u64, "train".to_string());
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--out" => out = flags.value(&flag),
            "--count" => count = flags.number(&flag),
            "--seed" => seed = flags.number(&flag),
            "--vocabulary" => vocabulary = Some(read_file(&flags.value(&flag))),
            "--stage" => {
                stage = match flags.value(&flag).as_str() {
                    "names" => Stage::Names,
                    "styles" => Stage::Styles,
                    "forms" => Stage::Forms,
                    other => fail(&format!("--stage is names, styles or forms, not {other}")),
                }
            }
            "--id-prefix" => id_prefix = flags.value(&flag),
            _ => flags.unknown(&flag),
        }
    }
    if out.is_empty() {
        fail(USAGE);
    }
    let examples = match &vocabulary {
        Some(words) => trainset::generate_from_vocabulary(stage, words, seed, count, &id_prefix),
        None => trainset::generate(stage, seed, count, &id_prefix),
    };
    let written = (|| -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&out)?);
        for example in &examples {
            writeln!(file, "{}", trainset::to_json_line(example))?;
        }
        file.flush()
    })();
    if let Err(error) = written {
        fail(&format!("{out}: {error}"));
    }
    let labeled = examples.iter().filter(|example| !example.spans.is_empty()).count();
    println!("{} examples, {labeled} with labels, in {out}", examples.len());
}
