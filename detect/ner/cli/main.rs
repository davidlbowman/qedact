use ner::{Aggregation, Entity, Model, Precision};
use std::io::Write;
use std::time::Instant;

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let flag = |name: &str| arguments.iter().any(|argument| argument == name);
    let value = |name: &str| arguments.iter().position(|argument| argument == name).and_then(|flag| arguments.get(flag + 1)).cloned();
    let Some(folder) = value("--model") else {
        eprintln!("usage: cli --model DIR [--aggregation simple|max] [--precision f32|int16] [--tokens | --bench] < lines of JSON strings");
        eprintln!("       cli --model DIR --pack DIR, which writes the model with 8-bit word embeddings and 16-bit weights");
        std::process::exit(2);
    };
    if let Some(packed_folder) = value("--pack") {
        if let Err(error) = ner::pack(&folder, &packed_folder) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let started = Instant::now();
    let precision = match value("--precision").as_deref() {
        None | Some("f32") => Precision::F32,
        Some("int16") => Precision::Int16,
        Some(other) => {
            eprintln!("unknown precision {other}: f32 or int16");
            std::process::exit(2);
        }
    };
    let loaded = match value("--aggregation").as_deref() {
        Some("simple") => Model::load_with_aggregation(&folder, Some(Aggregation::Simple), precision),
        Some("max") => Model::load_with_aggregation(&folder, Some(Aggregation::Max), precision),
        Some(other) => Err(format!("unknown aggregation {other}")),
        None => Model::load(&folder, precision),
    };
    let model = match loaded {
        Ok(model) => model,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let load_seconds = started.elapsed().as_secs_f64();
    let texts = json_lines::read_strings();
    if flag("--bench") {
        print_timings(&model, &texts, load_seconds);
        return;
    }
    let mut stdout = std::io::stdout().lock();
    for text in &texts {
        let mut line = String::from("{\"entities\":");
        write_entities(&mut line, &model.entities(text));
        if flag("--tokens") {
            line.push_str(",\"tokens\":[");
            for (index, token) in model.tokens(text).iter().enumerate() {
                let logits: Vec<String> = token.logits.iter().map(f32::to_string).collect();
                let comma = if index > 0 { "," } else { "" };
                line.push_str(&format!("{comma}{{\"id\":{},\"start\":{},\"end\":{},\"logits\":[{}]}}", token.id, token.start, token.end, logits.join(",")));
            }
            line.push(']');
        }
        line.push('}');
        let _ = writeln!(stdout, "{line}");
    }
}

fn write_entities(line: &mut String, entities: &[Entity]) {
    line.push('[');
    for (index, entity) in entities.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&format!("{{\"start\":{},\"end\":{},\"label\":", entity.start, entity.end));
        json::write_string(line, &entity.label);
        line.push_str(&format!(",\"score\":{}}}", entity.score));
    }
    line.push(']');
}

fn print_timings(model: &Model, texts: &[String], load_seconds: f64) {
    println!("load: {:.2} s", load_seconds);
    if texts.is_empty() {
        return;
    }
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let _ = model.entities(texts[0]);
    let best_of_three_ms_per_text = |run: &dyn Fn()| {
        (0..3)
            .map(|_| {
                let started = Instant::now();
                run();
                started.elapsed().as_secs_f64() * 1000.0 / texts.len() as f64
            })
            .fold(f64::INFINITY, f64::min)
    };
    let alone = best_of_three_ms_per_text(&|| texts.iter().for_each(|text| drop(model.entities(text))));
    println!("one at a time: {alone:.1} ms per text, over {} texts", texts.len());
    let small = best_of_three_ms_per_text(&|| texts.chunks(4).for_each(|batch| drop(model.entities_batch(batch))));
    println!("in batches of 4: {small:.2} ms per text");
    let batched = best_of_three_ms_per_text(&|| texts.chunks(32).for_each(|batch| drop(model.entities_batch(batch))));
    println!("in batches of 32: {batched:.2} ms per text");
}
