//! Finds entities in text with a model directory, for checks against Hugging Face and timing.
//!
//! `cli --model DIR [--aggregation simple|max] [--precision f32|int16] [--tokens | --bench]` reads JSON strings from
//! stdin, one per line, and prints one JSON object per line: `{"entities": [{"start", "end",
//! "label", "score"}, ...]}`, with byte offsets. `--tokens` adds each token's id, offsets and
//! logits. `--bench` prints timings instead: loading, then the best of three rounds of each text alone,
//! and of batches of 4 and 32.

use ner::{Aggregation, Entity, Model, Precision};
use std::io::{BufRead, Write};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let Some(dir) = value("--model") else {
        eprintln!("usage: cli --model DIR [--aggregation simple|max] [--precision f32|int16] [--tokens | --bench] < lines of JSON strings");
        std::process::exit(2);
    };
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
        Some("simple") => Model::open(&dir, Some(Aggregation::Simple), precision),
        Some("max") => Model::open(&dir, Some(Aggregation::Max), precision),
        Some(other) => Err(format!("unknown aggregation {other}")),
        None => Model::open(&dir, None, precision),
    };
    let model = match loaded {
        Ok(model) => model,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let load_seconds = started.elapsed().as_secs_f64();
    let mut texts = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap_or_default();
        match json::parse(&line) {
            Ok(json::Value::String(text)) => texts.push(text),
            _ => {
                eprintln!("not a JSON string: {line}");
                std::process::exit(1);
            }
        }
    }
    if flag("--bench") {
        bench(&model, &texts, load_seconds);
        return;
    }
    let mut out = std::io::stdout().lock();
    for text in &texts {
        let mut line = String::from("{\"entities\":");
        write_entities(&mut line, &model.entities(text));
        if flag("--tokens") {
            line.push_str(",\"tokens\":[");
            for (i, token) in model.tokens(text).iter().enumerate() {
                let logits: Vec<String> = token.logits.iter().map(|l| l.to_string()).collect();
                let comma = if i > 0 { "," } else { "" };
                line.push_str(&format!("{comma}{{\"id\":{},\"start\":{},\"end\":{},\"logits\":[{}]}}", token.id, token.start, token.end, logits.join(",")));
            }
            line.push(']');
        }
        line.push('}');
        let _ = writeln!(out, "{line}");
    }
}

fn write_entities(out: &mut String, entities: &[Entity]) {
    out.push('[');
    for (i, e) in entities.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"start\":{},\"end\":{},\"label\":", e.start, e.end));
        json::write_string(out, &e.label);
        out.push_str(&format!(",\"score\":{}}}", e.score));
    }
    out.push(']');
}

fn bench(model: &Model, texts: &[String], load_seconds: f64) {
    println!("load: {:.2} s", load_seconds);
    if texts.is_empty() {
        return;
    }
    let refs: Vec<&str> = texts.iter().map(|t| t.as_str()).collect();
    let _ = model.entities(refs[0]);
    // The best of three rounds, since other work on the machine only ever slows a round.
    let best = |run: &dyn Fn()| {
        (0..3)
            .map(|_| {
                let started = Instant::now();
                run();
                started.elapsed().as_secs_f64() * 1000.0 / texts.len() as f64
            })
            .fold(f64::INFINITY, f64::min)
    };
    let alone = best(&|| refs.iter().for_each(|text| drop(model.entities(text))));
    println!("one at a time: {alone:.1} ms per text, over {} texts", texts.len());
    let small = best(&|| refs.chunks(4).for_each(|batch| drop(model.entities_batch(batch))));
    println!("in batches of 4: {small:.2} ms per text");
    let batched = best(&|| refs.chunks(32).for_each(|batch| drop(model.entities_batch(batch))));
    println!("in batches of 32: {batched:.2} ms per text");
}
