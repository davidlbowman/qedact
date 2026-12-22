use cli::{fail, read_file, workspace_path, Flags};
use engine::{merge, Detector, Hit, Policy};
use evaluation::corpus::{to_json, Item, Span};

use crate::inputs::{files_in, read_requests};
use crate::sample::{Sampled, Sampler};
use crate::{private_file, PRIVACY_WARNING};

const DETECTION_BATCH: usize = 64;
const DETECTOR_CACHE: usize = 100_000;
const UNNAMED_SERVICE: &str = "unnamed-service";

struct Options {
    out: String,
    policy: String,
    models: String,
    patterns_only: bool,
    per_group: usize,
    max_texts: usize,
    seed: u64,
    overwrite: bool,
    inputs: Vec<String>,
}

fn parse_options(mut flags: Flags) -> Options {
    let mut options = Options {
        out: String::new(),
        policy: "apps/qedact/qedact.toml".to_string(),
        models: "models".to_string(),
        patterns_only: false,
        per_group: 3,
        max_texts: 2000,
        seed: 1,
        overwrite: false,
        inputs: Vec::new(),
    };
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--out" => options.out = flags.value(&flag),
            "--policy" => options.policy = flags.value(&flag),
            "--models" => options.models = flags.value(&flag),
            "--patterns-only" => options.patterns_only = true,
            "--per-group" => options.per_group = flags.number(&flag),
            "--max-texts" => options.max_texts = flags.number(&flag),
            "--seed" => options.seed = flags.number(&flag),
            "--force" => options.overwrite = true,
            flag if flag.starts_with("--") => flags.unknown(flag),
            input => options.inputs.push(workspace_path(input)),
        }
    }
    if options.out.is_empty() || options.inputs.is_empty() {
        fail("build needs --out FILE and at least one INPUT");
    }
    if !options.overwrite && std::path::Path::new(&workspace_path(&options.out)).exists() {
        fail(&format!("{} exists; --force replaces it", options.out));
    }
    options
}

pub fn run(flags: Flags) {
    let options = parse_options(flags);
    let policy = Policy::parse(&read_file(&options.policy)).unwrap_or_else(|error| fail(&format!("{}: {error}", options.policy)));
    let mut sampler = Sampler::new(options.per_group, options.seed);
    let mut request_count = 0;
    for file in files_in(&options.inputs).unwrap_or_else(|error| fail(&error)) {
        for request in read_requests(&file).unwrap_or_else(|error| fail(&error)) {
            let texts = otlp_redaction::collect_texts_with_origins(&policy, request.signal, &request.protobuf)
                .unwrap_or_else(|error| fail(&format!("{file}: not OTLP {}: {error:?}", request.signal.name())));
            for (text, origin) in texts {
                sampler.offer(text, origin);
            }
            request_count += 1;
        }
    }
    println!("read {request_count} requests: {} distinct texts in {} groups", sampler.distinct_texts(), sampler.groups());
    let sampled = sampler.take(options.max_texts);
    let detector = if options.patterns_only {
        Detector::patterns_only(DETECTOR_CACHE)
    } else {
        Detector::new(&policy, &workspace_path(&options.models), DETECTOR_CACHE).unwrap_or_else(|error| fail(&error))
    };
    let items = pre_labeled(&detector, &policy, &sampled);
    let lines: String = items.iter().map(|item| to_json(item) + "\n").collect();
    private_file::write_new(&workspace_path(&options.out), lines.as_bytes(), options.overwrite).unwrap_or_else(|error| fail(&error));
    eprintln!("{PRIVACY_WARNING}");
    println!("wrote {} texts to {}, each marked unreviewed; next: label review {}", items.len(), options.out, options.out);
}

fn pre_labeled(detector: &Detector, policy: &Policy, sampled: &[Sampled]) -> Vec<Item> {
    let mut items = Vec::with_capacity(sampled.len());
    for batch in sampled.chunks(DETECTION_BATCH) {
        let texts: Vec<String> = batch.iter().map(|sampled| sampled.text.clone()).collect();
        let (hits, _) = detector.analyze(&texts, policy);
        for (sampled, text_hits) in batch.iter().zip(hits) {
            items.push(item(items.len(), sampled, text_hits));
        }
    }
    items
}

fn item(index: usize, sampled: &Sampled, hits: Vec<Hit>) -> Item {
    let service = if sampled.origin.service.is_empty() { UNNAMED_SERVICE } else { sampled.origin.service.as_str() };
    let spans = merge(hits)
        .into_iter()
        .map(|hit| Span { start: hit.start, end: hit.end, entity: hit.entity, name_origin: String::new(), optional: false })
        .collect();
    Item {
        id: format!("{service}-{index:05}"),
        category: service.to_string(),
        text: sampled.text.clone(),
        spans,
        field: sampled.origin.field.clone(),
        reviewed: false,
    }
}
