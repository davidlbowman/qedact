use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use cli::{fail, read_file, workspace_path, Flags};
use engine::{Detector, Hit, Policy, Stats, TextOrigin};
use evaluation::corpus::{parse_items, Item};
use evaluation::recorded::RecordedDetections;
use evaluation::score::{Counts, Score};
use json::Value;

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

const CONTEXT_BYTES_AROUND_A_MISS: usize = 80;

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
    let summary = summarize(&options, &detections, &score);
    report(&options, &detections, &score);
    if options.misses_to_show > 0 {
        show_misses(&score, &items, &detections.hits_by_item, options.misses_to_show);
    }
    if let Some(path) = &options.compare {
        let baseline = json::parse(&read_file(path)).unwrap_or_else(|_| fail(&format!("{path} isn't JSON")));
        compare(path, &baseline, &summary);
    }
    if let Some(path) = &options.json {
        let mut out = String::new();
        write_pretty_json(&mut out, &summary, 0);
        out.push('\n');
        std::fs::write(workspace_path(path), out).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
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

fn percent(fraction: f64) -> String {
    format!("{:5.1}%", fraction * 100.0)
}

fn percent_or_dash(counts: &Counts, rate: fn(&Counts) -> f64) -> String {
    if counts.values == 0 {
        "     -".to_string()
    } else {
        percent(rate(counts))
    }
}

fn alarms_per_thousand(alarms: usize, texts: usize) -> f64 {
    alarms as f64 * 1000.0 / texts as f64
}

fn report(options: &Options, detections: &Detections, score: &Score) {
    let overall = &score.overall;
    if options.spans.is_some() {
        println!("{} detection on {}", detections.system.join(" + "), options.corpus);
    } else {
        println!("QEDact detection on {}", options.corpus);
        println!("policy {}, models {}", options.policy, detections.system.join(" + "));
    }
    if let Some(category) = &options.category {
        println!("category {category}");
    }
    if options.read_all {
        println!("every text read by the models: template cache and gate off");
    }
    if let Some(warmup) = &options.warmup {
        println!("warmed up on {warmup}");
    }
    println!(
        "{} texts ({} with PHI, {} negative), {} labeled values",
        score.texts,
        score.texts - score.negatives,
        score.negatives,
        overall.values
    );
    println!();
    println!("  leak rate            {}   {} of {} values not fully redacted", percent(overall.leak_rate()), overall.partial + overall.missed, overall.values);
    println!("    missed outright    {}", percent(overall.missed_rate()));
    println!("    partly covered     {}", percent(overall.partial_rate()));
    println!("  character recall     {}", percent(overall.character_recall()));
    println!("  type accuracy        {}   of fully covered values", percent(overall.type_accuracy()));
    let date_alarms = score.date_alarm_count();
    println!(
        "  false alarms         {:6.1} per 1000 texts   ({:.1} of them DATE_TIME, {:.1} the rest)",
        score.per_thousand_texts(score.alarm_count),
        score.per_thousand_texts(date_alarms),
        score.per_thousand_texts(score.alarm_count - date_alarms)
    );
    println!(
        "  negatives with a hit {}   {}, not counting DATE_TIME",
        percent(score.share_of_negatives(score.negatives_hit)),
        percent(score.share_of_negatives(score.negatives_hit_not_date)).trim()
    );
    match (detections.texts_per_second, detections.detection_seconds) {
        (Some(texts_per_second), Some(seconds)) => println!(
            "  throughput           {:6.1} texts/s   ({} texts in {:.1} s of detection; models loaded in {:.1} s)",
            texts_per_second, score.texts, seconds, detections.load_seconds
        ),
        (Some(texts_per_second), None) => println!("  throughput           {:6.1} texts/s   as the system's run measured it", texts_per_second),
        (None, _) => {}
    }
    report_by_entity(score);
    report_by_category(score);
    report_by_name_origin(score);
    report_false_alarms(score);
    report_confusion(score);
}

fn report_by_entity(score: &Score) {
    println!();
    println!("  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}", "by entity", "values", "leak", "missed", "partial", "chars", "type ok");
    let mut entities: Vec<(&String, &Counts)> = score.by_entity.iter().collect();
    entities.sort_by(|left, right| right.1.values.cmp(&left.1.values).then(left.0.cmp(right.0)));
    for (entity, counts) in entities {
        println!(
            "  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}",
            entity,
            counts.values,
            percent(counts.leak_rate()),
            percent(counts.missed_rate()),
            percent(counts.partial_rate()),
            percent(counts.character_recall()),
            percent(counts.type_accuracy())
        );
    }
}

fn report_by_category(score: &Score) {
    println!();
    println!("  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12}", "by category", "texts", "values", "leak", "partial", "chars", "alarms/1000");
    for (category, texts) in &score.category_texts {
        let counts = score.by_category.get(category).cloned().unwrap_or_default();
        let alarms = score.alarms_by_category.get(category).copied().unwrap_or(0);
        println!(
            "  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12.1}",
            category,
            texts,
            counts.values,
            percent_or_dash(&counts, Counts::leak_rate),
            percent_or_dash(&counts, Counts::partial_rate),
            percent_or_dash(&counts, Counts::character_recall),
            alarms_per_thousand(alarms, *texts)
        );
    }
}

fn report_by_name_origin(score: &Score) {
    if score.by_name_origin.is_empty() {
        return;
    }
    println!();
    println!("  {:<32} {:>6} {:>7} {:>7} {:>8}", "names by origin", "values", "leak", "partial", "chars");
    for (origin, counts) in &score.by_name_origin {
        println!(
            "  {:<32} {:>6} {:>7} {:>7} {:>8}",
            origin,
            counts.values,
            percent(counts.leak_rate()),
            percent(counts.partial_rate()),
            percent(counts.character_recall())
        );
    }
}

fn report_false_alarms(score: &Score) {
    println!();
    println!("  {:<32} {:>8} {:>12} {:>16}", "false alarms by hit entity", "hits", "per 1000", "negatives with");
    let mut alarms: Vec<(&String, &usize)> = score.alarms_by_entity.iter().collect();
    alarms.sort_by(|left, right| right.1.cmp(left.1).then(left.0.cmp(right.0)));
    for (entity, hits) in alarms {
        let negatives_hit = score.negatives_hit_by_entity.get(entity).copied().unwrap_or(0);
        println!(
            "  {:<32} {:>8} {:>12.1} {:>16}",
            entity,
            hits,
            score.per_thousand_texts(*hits),
            percent(score.share_of_negatives(negatives_hit))
        );
    }
}

fn report_confusion(score: &Score) {
    if score.confusion.is_empty() {
        return;
    }
    println!();
    println!("  covered under another entity (label -> hit)");
    let mut pairs: Vec<(&(String, String), &usize)> = score.confusion.iter().collect();
    pairs.sort_by(|left, right| right.1.cmp(left.1));
    for ((label, hit), count) in pairs.into_iter().take(12) {
        println!("    {:<30} -> {:<30} {:>5}", label, hit, count);
    }
}

fn marked_in_context(text: &str, start: usize, end: usize) -> String {
    let mut from = start.saturating_sub(CONTEXT_BYTES_AROUND_A_MISS);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (end + CONTEXT_BYTES_AROUND_A_MISS).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let one_line = |piece: &str| piece.replace('\n', "⏎").replace('\t', " ");
    format!(
        "{}{}⟦{}⟧{}{}",
        if from > 0 { "…" } else { "" },
        one_line(&text[from..start]),
        one_line(&text[start..end]),
        one_line(&text[end..to]),
        if to < text.len() { "…" } else { "" }
    )
}

fn evenly_spaced_sample<T: Clone>(list: &[T], count: usize) -> Vec<T> {
    if list.len() <= count {
        return list.to_vec();
    }
    (0..count).map(|index| list[index * list.len() / count].clone()).collect()
}

fn show_misses(score: &Score, items: &[Item], hits_by_item: &[Vec<Hit>], count: usize) {
    println!();
    println!("Sample leaks ({} of {}):", count.min(score.misses.len()), score.misses.len());
    for miss in evenly_spaced_sample(&score.misses, count) {
        let item = &items[miss.item];
        let span = &item.spans[miss.span];
        println!("  [{}] {} {}: {}", item.id, span.entity, miss.outcome.name(), marked_in_context(&item.text, span.start, span.end));
        let nearby: Vec<String> = hits_by_item[miss.item]
            .iter()
            .filter(|hit| hit.start < span.end + CONTEXT_BYTES_AROUND_A_MISS && hit.end + CONTEXT_BYTES_AROUND_A_MISS > span.start)
            .map(|hit| format!("{:?} {} {:.2} {}", &item.text[hit.start..hit.end], hit.entity, hit.score, hit.detector))
            .collect();
        if !nearby.is_empty() {
            println!("      hits nearby: {}", nearby.join("; "));
        }
    }
    println!();
    println!("Sample false alarms ({} of {}):", count.min(score.alarms.len()), score.alarms.len());
    for alarm in evenly_spaced_sample(&score.alarms, count) {
        let item = &items[alarm.item];
        let hit = &alarm.hit;
        println!("  [{}] {} {:.2} {}: {}", item.id, hit.entity, hit.score, hit.detector, marked_in_context(&item.text, hit.start, hit.end));
    }
}

fn decimal(value: f64) -> Value {
    Value::Number(format!("{:.4}", value))
}

fn whole(count: usize) -> Value {
    Value::Number(count.to_string())
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

fn counts_members(counts: &Counts) -> Vec<(&'static str, Value)> {
    vec![
        ("values", whole(counts.values)),
        ("leak_rate", decimal(counts.leak_rate())),
        ("missed_rate", decimal(counts.missed_rate())),
        ("partial_rate", decimal(counts.partial_rate())),
        ("char_recall", decimal(counts.character_recall())),
        ("type_accuracy", decimal(counts.type_accuracy())),
    ]
}

fn summarize(options: &Options, detections: &Detections, score: &Score) -> Value {
    let date_alarms = score.date_alarm_count();
    let mut overall = counts_members(&score.overall);
    overall.extend(vec![
        ("false_alarms_per_1000", decimal(score.per_thousand_texts(score.alarm_count))),
        ("false_alarms_per_1000_not_date", decimal(score.per_thousand_texts(score.alarm_count - date_alarms))),
        ("date_false_alarms_per_1000", decimal(score.per_thousand_texts(date_alarms))),
        ("negatives_with_hit", decimal(score.share_of_negatives(score.negatives_hit))),
        ("negatives_with_hit_not_date", decimal(score.share_of_negatives(score.negatives_hit_not_date))),
        ("texts_per_second", detections.texts_per_second.map(decimal).unwrap_or(Value::Null)),
    ]);
    let by_entity = score.by_entity.iter().map(|(entity, counts)| (entity.clone(), object(counts_members(counts)))).collect();
    let mut by_category = Vec::new();
    for (category, texts) in &score.category_texts {
        let counts = score.by_category.get(category).cloned().unwrap_or_default();
        let alarms = score.alarms_by_category.get(category).copied().unwrap_or(0);
        let mut members = vec![("texts", whole(*texts))];
        members.extend(counts_members(&counts));
        members.push(("false_alarms_per_1000", decimal(alarms_per_thousand(alarms, *texts))));
        by_category.push((category.clone(), object(members)));
    }
    let by_name_origin = score.by_name_origin.iter().map(|(origin, counts)| (origin.clone(), object(counts_members(counts)))).collect();
    let mut false_alarms = Vec::new();
    for (entity, hits) in &score.alarms_by_entity {
        let negatives_hit = score.negatives_hit_by_entity.get(entity).copied().unwrap_or(0);
        false_alarms.push((
            entity.clone(),
            object(vec![
                ("hits", whole(*hits)),
                ("per_1000", decimal(score.per_thousand_texts(*hits))),
                ("negatives_with", decimal(score.share_of_negatives(negatives_hit))),
            ]),
        ));
    }
    object(vec![
        ("corpus", Value::String(options.corpus.clone())),
        ("policy", if options.spans.is_some() { Value::Null } else { Value::String(options.policy.clone()) }),
        ("models", Value::Array(detections.system.iter().cloned().map(Value::String).collect())),
        ("category", options.category.clone().map(Value::String).unwrap_or(Value::Null)),
        ("read_all", Value::Bool(options.read_all)),
        ("warmup", options.warmup.clone().map(Value::String).unwrap_or(Value::Null)),
        ("texts", whole(score.texts)),
        ("negatives", whole(score.negatives)),
        ("overall", object(overall)),
        ("by_entity", Value::Object(by_entity)),
        ("by_category", Value::Object(by_category)),
        ("by_origin", Value::Object(by_name_origin)),
        ("false_alarms", Value::Object(false_alarms)),
    ])
}

fn holds_only_plain_values(value: &Value) -> bool {
    match value {
        Value::Object(members) => members.iter().all(|(_, member)| !matches!(member, Value::Object(_) | Value::Array(_))),
        _ => true,
    }
}

fn write_pretty_json(out: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Object(members) if !holds_only_plain_values(value) => {
            out.push_str("{\n");
            for (index, (key, member)) in members.iter().enumerate() {
                out.push_str(&"  ".repeat(depth + 1));
                json::write_string(out, key);
                out.push_str(": ");
                write_pretty_json(out, member, depth + 1);
                if index + 1 < members.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
        _ => json::write(out, value),
    }
}

fn lookup<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut at = value;
    for key in path {
        at = at.get(key)?;
    }
    Some(at)
}

fn number_at(value: &Value, path: &[&str]) -> Option<f64> {
    lookup(value, path).and_then(|found| found.as_f64())
}

fn keys_at(value: &Value, path: &[&str]) -> BTreeSet<String> {
    match lookup(value, path) {
        Some(Value::Object(members)) => members.iter().map(|(key, _)| key.clone()).collect(),
        _ => BTreeSet::new(),
    }
}

fn keys_in_either(before: &Value, after: &Value, section: &str) -> BTreeSet<String> {
    keys_at(before, &[section]).union(&keys_at(after, &[section])).cloned().collect()
}

#[derive(Clone, Copy)]
enum Measure {
    Rate,
    Amount,
}

#[derive(Clone, Copy, PartialEq)]
enum Better {
    Higher,
    Lower,
}

fn print_change(label: &str, before: Option<f64>, after: Option<f64>, measure: Measure, better: Better) {
    let shown = |value: Option<f64>| match (value, measure) {
        (None, _) => "-".to_string(),
        (Some(value), Measure::Rate) => format!("{:.1}%", value * 100.0),
        (Some(value), Measure::Amount) => format!("{:.1}", value),
    };
    let change = match (before, after) {
        (Some(before), Some(after)) => {
            let difference = after - before;
            let (described, negligible) = match measure {
                Measure::Rate => (format!("{:+.1} pp", difference * 100.0), difference.abs() < 0.0005),
                Measure::Amount if before != 0.0 => {
                    (format!("{:+.1}%", difference / before * 100.0), difference.abs() < 1e-9 || (difference / before).abs() < 0.005)
                }
                Measure::Amount => (format!("{:+.1}", difference), difference.abs() < 1e-9),
            };
            if negligible {
                "=".to_string()
            } else {
                let arrow = if difference > 0.0 { "↑" } else { "↓" };
                let verdict = if (difference > 0.0) == (better == Better::Higher) { "better" } else { "worse" };
                format!("{arrow} {described}  {verdict}")
            }
        }
        _ => "new".to_string(),
    };
    println!("  {:<40} {:>9} {:>9}   {}", label, shown(before), shown(after), change);
}

const OVERALL_CHANGES: [(&str, &str, Measure, Better); 11] = [
    ("leak rate", "leak_rate", Measure::Rate, Better::Lower),
    ("  missed", "missed_rate", Measure::Rate, Better::Lower),
    ("  partial", "partial_rate", Measure::Rate, Better::Lower),
    ("character recall", "char_recall", Measure::Rate, Better::Higher),
    ("type accuracy", "type_accuracy", Measure::Rate, Better::Higher),
    ("false alarms per 1000 texts", "false_alarms_per_1000", Measure::Amount, Better::Lower),
    ("  not DATE_TIME", "false_alarms_per_1000_not_date", Measure::Amount, Better::Lower),
    ("  DATE_TIME", "date_false_alarms_per_1000", Measure::Amount, Better::Lower),
    ("negatives with a hit", "negatives_with_hit", Measure::Rate, Better::Lower),
    ("  not DATE_TIME", "negatives_with_hit_not_date", Measure::Rate, Better::Lower),
    ("texts per second", "texts_per_second", Measure::Amount, Better::Higher),
];

fn compare(path: &str, before: &Value, after: &Value) {
    println!();
    println!("Compared with {path}");
    println!("  {:<40} {:>9} {:>9}", "", "before", "after");
    for (label, key, measure, better) in OVERALL_CHANGES {
        print_change(label, number_at(before, &["overall", key]), number_at(after, &["overall", key]), measure, better);
    }
    for (section, title) in [("by_entity", "leak rate by entity"), ("by_category", "leak rate by category"), ("by_origin", "leak rate by name origin")] {
        println!("  {title}");
        for name in keys_in_either(before, after, section) {
            let values = number_at(after, &[section, &name, "values"]).or_else(|| number_at(before, &[section, &name, "values"])).unwrap_or(0.0);
            if values == 0.0 {
                continue;
            }
            let leak_rate = |summary: &Value| number_at(summary, &[section, &name, "leak_rate"]);
            print_change(&format!("  {name}"), leak_rate(before), leak_rate(after), Measure::Rate, Better::Lower);
        }
    }
    println!("  false alarms per 1000 texts, by category");
    for name in keys_in_either(before, after, "by_category") {
        let alarms = |summary: &Value| number_at(summary, &["by_category", &name, "false_alarms_per_1000"]);
        print_change(&format!("  {name}"), alarms(before), alarms(after), Measure::Amount, Better::Lower);
    }
    println!("  false alarms per 1000 texts, by hit entity");
    for name in keys_in_either(before, after, "false_alarms") {
        let alarms = |summary: &Value| number_at(summary, &["false_alarms", &name, "per_1000"]).or(Some(0.0));
        print_change(&format!("  {name}"), alarms(before), alarms(after), Measure::Amount, Better::Lower);
    }
}
