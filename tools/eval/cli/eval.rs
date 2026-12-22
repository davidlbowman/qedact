mod comparison;
mod report;
mod summary;

use std::time::{Duration, Instant};

use cli::{fail, read_file, workspace_path, Flags};
use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use evaluation::item::{parse_items, Item};
use evaluation::recorded::RecordedDetections;
use evaluation::score::Score;

const USAGE: &str = "eval --policy FILE --models DIR --corpus FILE [--json OUT] [--compare BASELINE] [--category NAME]
     [--show-misses N] [--batch N] [--read-all] [--warmup FILE] [--sample N] [--prompts]
eval --spans FILE --corpus FILE [--json OUT] [--compare BASELINE] [--category NAME] [--show-misses N] [--sample N]

Scores qedact's detection on a labeled corpus, or another system's detections recorded in FILE:
JSON lines, the first naming the system and its texts_per_second, then one per text with its id
and its hits, each a start and end in bytes with an entity and a score.
  --category     a category, or a prefix ending in *
  --read-all     turn off the engine's shortcuts past the name models, the template cache and the
                 gate, so the models read every text with letters
  --warmup FILE  run another corpus through the detector first, unscored, so what it learns from
                 traffic is learned
  --sample N     score only N texts, spread evenly through the corpus, always the same ones
  --prompts      scan as the prompt adapter does: texts cut into pieces, JSON kept whole, values
                 under sensitive keys redacted; for corpus/prompts-*.jsonl and tools-*.jsonl";

struct Options {
    policy: String,
    models: String,
    corpus: String,
    json: Option<String>,
    compare: Option<String>,
    category: Option<String>,
    misses_to_show: usize,
    batch: usize,
    read_all: bool,
    warmup: Option<String>,
    spans: Option<String>,
    sample: Option<usize>,
    prompts: bool,
}

fn parse_options() -> Options {
    let mut options = Options {
        policy: "apps/qedact/qedact.toml".to_string(),
        models: "models".to_string(),
        corpus: "tools/eval/corpus/test.jsonl".to_string(),
        json: None,
        compare: None,
        category: None,
        misses_to_show: 0,
        batch: 64,
        read_all: false,
        warmup: None,
        spans: None,
        sample: None,
        prompts: false,
    };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--policy" => options.policy = flags.value(&flag),
            "--models" => options.models = flags.value(&flag),
            "--corpus" => options.corpus = flags.value(&flag),
            "--json" => options.json = Some(flags.value(&flag)),
            "--compare" => options.compare = Some(flags.value(&flag)),
            "--category" => options.category = Some(flags.value(&flag)),
            "--show-misses" => options.misses_to_show = flags.number(&flag),
            "--batch" => options.batch = flags.number(&flag),
            "--read-all" => options.read_all = true,
            "--warmup" => options.warmup = Some(flags.value(&flag)),
            "--spans" => options.spans = Some(flags.value(&flag)),
            "--sample" => options.sample = Some(flags.number(&flag)),
            "--prompts" => options.prompts = true,
            _ => flags.unknown(&flag),
        }
    }
    if options.batch == 0 {
        fail("--batch must be at least 1");
    }
    if options.sample == Some(0) {
        fail("--sample must be at least 1");
    }
    options
}

fn category_matches(category: &str, filter: &Option<String>) -> bool {
    match filter {
        None => true,
        Some(filter) => match filter.strip_suffix('*') {
            Some(prefix) => category.starts_with(prefix),
            None => category == filter,
        },
    }
}

struct Detections {
    system: Vec<String>,
    hits_by_item: Vec<Vec<Hit>>,
    texts_per_second: Option<f64>,
    detection_seconds: Option<f64>,
    load_seconds: f64,
}

fn main() {
    let options = parse_options();
    let (items, unreviewed): (Vec<Item>, Vec<Item>) =
        read_corpus(&options.corpus).into_iter().filter(|item| category_matches(&item.category, &options.category)).partition(|item| item.reviewed);
    let items = match options.sample {
        Some(count) => evenly_spaced_sample(&items, count),
        None => items,
    };
    if !unreviewed.is_empty() {
        eprintln!("eval: left out {} texts not yet reviewed; their labels are the detector's own guesses (review them with `label review`)", unreviewed.len());
    }
    if items.is_empty() {
        fail("no reviewed texts to score");
    }
    let detections = match &options.spans {
        Some(path) => recorded_detections(path, &items),
        None => detect(&options, &items),
    };
    let mut score = Score::default();
    for (index, (item, hits)) in items.iter().zip(&detections.hits_by_item).enumerate() {
        score.add(index, item, hits);
    }
    let summary = summary::summarize(&options, &detections, &score);
    report::print(&options, &detections, &score);
    if options.misses_to_show > 0 {
        report::print_misses(&score, &items, &detections.hits_by_item, options.misses_to_show);
    }
    if let Some(path) = &options.compare {
        let baseline = json::parse(&read_file(path)).unwrap_or_else(|_| fail(&format!("{path} isn't JSON")));
        comparison::print(path, &baseline, &summary);
    }
    if let Some(path) = &options.json {
        std::fs::write(workspace_path(path), summary::pretty_json(&summary)).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
        println!("\nwrote {path}");
    }
}

fn recorded_detections(path: &str, items: &[Item]) -> Detections {
    let recorded = RecordedDetections::parse(&read_file(path)).unwrap_or_else(|error| fail(&format!("{path} {error}")));
    let hits_by_item = items.iter().map(|item| recorded.hits_for(item).unwrap_or_else(|error| fail(&format!("{path}: {error}")))).collect();
    Detections { system: vec![recorded.system.clone()], hits_by_item, texts_per_second: recorded.texts_per_second, detection_seconds: None, load_seconds: 0.0 }
}

fn detect(options: &Options, items: &[Item]) -> Detections {
    let started = Instant::now();
    let policy = load_policy(options);
    let uncached = 0;
    let detector = Detector::new(&policy, &workspace_path(&options.models), uncached).unwrap_or_else(|error| fail(&error));
    let load_seconds = started.elapsed().as_secs_f64();
    if let Some(path) = &options.warmup {
        let texts: Vec<String> = read_corpus(path).into_iter().map(|item| item.text).collect();
        for batch in texts.chunks(options.batch) {
            detector.analyze(batch, &policy);
        }
        eprintln!("eval: warmed up on {} texts of {path}", texts.len());
    }
    let mut hits_by_item: Vec<Vec<Hit>> = Vec::with_capacity(items.len());
    let mut detection_time = Duration::ZERO;
    for batch in items.chunks(options.batch) {
        let (hits, stats) = analyze_batch(options, &detector, &policy, batch);
        detection_time += stats.elapsed;
        hits_by_item.extend(hits);
        eprint!("\reval: {}/{} texts", hits_by_item.len(), items.len());
    }
    eprintln!();
    let seconds = detection_time.as_secs_f64().max(1e-9);
    Detections {
        system: detector.model_names(),
        hits_by_item,
        texts_per_second: Some(items.len() as f64 / seconds),
        detection_seconds: Some(seconds),
        load_seconds,
    }
}

fn analyze_batch(options: &Options, detector: &Detector, policy: &Policy, batch: &[Item]) -> (Vec<Vec<Hit>>, Stats) {
    let texts: Vec<String> = batch.iter().map(|item| item.text.clone()).collect();
    let origins: Vec<TextOrigin> = batch.iter().map(|item| TextOrigin { service: String::new(), field: item.field.clone() }).collect();
    if !options.prompts {
        let (hits, stats) = detector.analyze_from(&texts, &origins, policy);
        let counting = batch.iter().zip(hits).map(|(item, hits)| policy.hits_that_count_in(&item.field, &item.text, &hits)).collect();
        return (counting, stats);
    }
    let (scanned, stats) = prompt_redaction::scan::analyze(policy, detector, &texts, &origins);
    (scanned.into_iter().map(|text| text.hits).collect(), stats)
}

fn read_corpus(path: &str) -> Vec<Item> {
    parse_items(&read_file(path)).unwrap_or_else(|error| fail(&format!("{path} {error}")))
}

fn load_policy(options: &Options) -> Policy {
    let text = read_file(&options.policy);
    if options.read_all {
        let shortcuts_off = text.replacen("\n[detect]\n", "\n[detect]\ntemplate_cache = 0\ngate = { known_after = 0 }\n", 1);
        match Policy::parse(&shortcuts_off) {
            Ok(policy) if shortcuts_off != text => return policy,
            _ => eprintln!("eval: this engine takes no template_cache or gate settings; using the policy as written"),
        }
    }
    Policy::parse(&text).unwrap_or_else(|error| fail(&format!("{}: {error}", options.policy)))
}

fn evenly_spaced_sample<T: Clone>(list: &[T], count: usize) -> Vec<T> {
    if list.len() <= count {
        return list.to_vec();
    }
    (0..count).map(|index| list[index * list.len() / count].clone()).collect()
}
