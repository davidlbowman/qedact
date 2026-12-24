use cli::{fail, read_file, workspace_path, Flags};
use ner::{Entity, Model, Precision};
use std::fmt::Write as _;
use std::io::Write as _;

const USAGE: &str = "label_with_teachers: labels unlabeled text with what two teacher models say about it.

label_with_teachers --judge DIR --witness DIR --examples FILE --out FILE --entity LABEL=ENTITY ...

  --judge DIR            the teacher whose silence means that nothing is there
  --witness DIR          the teacher that has to agree before a span is labeled
  --examples FILE        texts, one JSON object per line
  --out FILE             the same texts with spans; one that isn't agreed on is UNCERTAIN, which the trainer ignores
  --entity LABEL=ENTITY  what a teacher's label means; repeat";

const UNCERTAIN: &str = "UNCERTAIN";
const TEXTS_PER_BATCH: usize = 256;

struct Meaning {
    label: String,
    entity: String,
}

fn load(folder: &str) -> Model {
    Model::load(&workspace_path(folder), Precision::Int16).unwrap_or_else(|error| fail(&error))
}

fn agreed_entity<'meanings>(found: &Entity, witnessed: &[Entity], meanings: &'meanings [Meaning]) -> &'meanings str {
    let meaning = |label: &str| meanings.iter().find(|meaning| meaning.label == label).map(|meaning| meaning.entity.as_str());
    let entity = meaning(&found.label);
    let is_agreed = witnessed.iter().any(|other| other.start == found.start && other.end == found.end && meaning(&other.label) == entity);
    entity.filter(|_| is_agreed).unwrap_or(UNCERTAIN)
}

fn main() {
    let mut flags = Flags::new(USAGE);
    let (mut judge, mut witness, mut examples, mut out, mut meanings) = (String::new(), String::new(), String::new(), String::new(), Vec::new());
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--judge" => judge = flags.value(&flag),
            "--witness" => witness = flags.value(&flag),
            "--examples" => examples = flags.value(&flag),
            "--out" => out = flags.value(&flag),
            "--entity" => {
                let pair = flags.value(&flag);
                let Some((label, entity)) = pair.split_once('=') else { fail(&format!("--entity takes LABEL=ENTITY, not {pair}")) };
                meanings.push(Meaning { label: label.to_string(), entity: entity.to_string() });
            }
            _ => flags.unknown(&flag),
        }
    }
    if [&judge, &witness, &examples, &out].iter().any(|value| value.is_empty()) {
        fail(USAGE);
    }
    let (judge, witness) = (load(&judge), load(&witness));
    let texts: Vec<String> = read_file(&examples)
        .lines()
        .map(|line| train::parse_example(line).unwrap_or_else(|error| fail(&format!("{examples}: {error}"))).text)
        .collect();
    let mut lines = String::new();
    let (mut agreed, mut uncertain) = (0usize, 0usize);
    for batch in texts.chunks(TEXTS_PER_BATCH) {
        let batch: Vec<&str> = batch.iter().map(String::as_str).collect();
        for ((text, found), witnessed) in batch.iter().zip(judge.entities_batch(&batch)).zip(witness.entities_batch(&batch)) {
            lines.push_str("{\"text\":");
            json::write_string(&mut lines, text);
            lines.push_str(",\"spans\":[");
            for (index, span) in found.iter().enumerate() {
                let entity = agreed_entity(span, &witnessed, &meanings);
                *(if entity == UNCERTAIN { &mut uncertain } else { &mut agreed }) += 1;
                let comma = if index > 0 { "," } else { "" };
                let _ = write!(lines, "{comma}{{\"start\":{},\"end\":{},\"entity\":\"{entity}\"}}", span.start, span.end);
            }
            lines.push_str("]}\n");
        }
    }
    std::fs::File::create(&out).and_then(|mut file| file.write_all(lines.as_bytes())).unwrap_or_else(|error| fail(&format!("{out}: {error}")));
    println!("{} texts in {out}: {agreed} agreed spans, {uncertain} uncertain", texts.len());
}
