//! Scores qedact's detection on a labeled corpus.
//!
//! eval --policy qedact/qedact.toml --models models --corpus demo/eval/corpus/test.jsonl
//!      [--json out.json] [--compare baseline.json] [--category X] [--show-misses N]
//!
//! Runs `engine::Detector` over the corpus in batches, as the service does, and reports what
//! leaked, what was flagged that isn't PHI, and how fast it went. See `demo/eval/README.md`.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use engine::{Detector, Hit, Policy};
use evaluation::corpus::{from_json, Item};
use evaluation::score::{Counts, Score};
use json::Value;

const USAGE: &str = "eval --policy FILE --models DIR --corpus FILE [--json OUT] [--compare BASELINE] [--category NAME]
     [--show-misses N] [--batch N] [--read-all] [--warmup FILE]

Scores qedact's detection on a labeled corpus.
  --category     a category, or a prefix ending in *
  --read-all     turn off the engine's shortcuts past the name models, the template cache and the
                 gate, so the models read every text with letters
  --warmup FILE  run another corpus through the detector first, unscored, so what it learns from
                 traffic is learned";

struct Args {
    policy: String,
    models: String,
    corpus: String,
    json: Option<String>,
    compare: Option<String>,
    category: Option<String>,
    show: usize,
    batch: usize,
    read_all: bool,
    warmup: Option<String>,
}

fn fail(message: &str) -> ! {
    eprintln!("eval: {message}");
    std::process::exit(2)
}

/// A path as given, or under the workspace when run by `bazel run`.
fn resolve(path: &str) -> String {
    if path.starts_with('/') {
        return path.to_string();
    }
    match std::env::var("BUILD_WORKSPACE_DIRECTORY") {
        Ok(root) => format!("{root}/{path}"),
        Err(_) => path.to_string(),
    }
}

fn args() -> Args {
    let mut a = Args {
        policy: "qedact/qedact.toml".to_string(),
        models: "models".to_string(),
        corpus: "demo/eval/corpus/test.jsonl".to_string(),
        json: None,
        compare: None,
        category: None,
        show: 0,
        batch: 64,
        read_all: false,
        warmup: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--policy" => a.policy = value(),
            "--models" => a.models = value(),
            "--corpus" => a.corpus = value(),
            "--json" => a.json = Some(value()),
            "--compare" => a.compare = Some(value()),
            "--category" => a.category = Some(value()),
            "--show-misses" => a.show = value().parse().unwrap_or_else(|_| fail("--show-misses takes a number")),
            "--batch" => a.batch = value().parse().unwrap_or_else(|_| fail("--batch takes a number")),
            "--read-all" => a.read_all = true,
            "--warmup" => a.warmup = Some(value()),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => fail(&format!("unknown flag {flag}\n\n{USAGE}")),
        }
    }
    if a.batch == 0 {
        fail("--batch must be at least 1");
    }
    a
}

fn wanted(category: &str, filter: &Option<String>) -> bool {
    match filter {
        None => true,
        Some(f) => match f.strip_suffix('*') {
            Some(prefix) => category.starts_with(prefix),
            None => category == f,
        },
    }
}

fn main() {
    let args = args();
    let started = Instant::now();
    let policy_text = std::fs::read_to_string(resolve(&args.policy)).unwrap_or_else(|e| fail(&format!("{}: {e}", args.policy)));
    let policy = load_policy(&args, &policy_text);
    let items: Vec<Item> = read_corpus(&args.corpus).into_iter().filter(|i| wanted(&i.category, &args.category)).collect();
    if items.is_empty() {
        fail("no texts to score");
    }
    // No cache: every text is analyzed, so the throughput is the detector's own.
    let detector = Detector::new(&policy, &resolve(&args.models), 0).unwrap_or_else(|e| fail(&e));
    let loaded = started.elapsed();
    if let Some(path) = &args.warmup {
        let texts: Vec<String> = read_corpus(path).into_iter().map(|i| i.text).collect();
        for chunk in texts.chunks(args.batch) {
            detector.analyze(chunk, &policy);
        }
        eprintln!("eval: warmed up on {} texts of {path}", texts.len());
    }
    let mut score = Score::default();
    let mut all_hits: Vec<Vec<Hit>> = Vec::with_capacity(items.len());
    let mut busy = Duration::ZERO;
    let mut done = 0;
    for chunk in items.chunks(args.batch) {
        let texts: Vec<String> = chunk.iter().map(|i| i.text.clone()).collect();
        let (hits, stats) = detector.analyze(&texts, &policy);
        busy += stats.elapsed;
        for (k, h) in hits.into_iter().enumerate() {
            score.add(done + k, &chunk[k], &h);
            all_hits.push(h);
        }
        done += chunk.len();
        eprint!("\reval: {done}/{} texts", items.len());
    }
    eprintln!();
    let seconds = busy.as_secs_f64().max(1e-9);
    let rate = items.len() as f64 / seconds;
    let summary = summarize(&args, &detector, &score, rate);
    report(&args, &detector, &score, rate, seconds, loaded.as_secs_f64());
    if args.show > 0 {
        show_misses(&score, &items, &all_hits, args.show);
    }
    if let Some(path) = &args.compare {
        let text = std::fs::read_to_string(resolve(path)).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        let before = json::parse(&text).unwrap_or_else(|_| fail(&format!("{path} isn't JSON")));
        compare(path, &before, &summary);
    }
    if let Some(path) = &args.json {
        let mut out = String::new();
        pretty(&mut out, &summary, 0);
        out.push('\n');
        std::fs::write(resolve(path), out).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        println!("\nwrote {path}");
    }
}

fn read_corpus(path: &str) -> Vec<Item> {
    let corpus = std::fs::read_to_string(resolve(path)).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    let mut items = Vec::new();
    for (n, line) in corpus.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        items.push(from_json(line).unwrap_or_else(|e| fail(&format!("{path} line {}: {e}", n + 1))));
    }
    items
}

/// The policy, with the shortcuts past the models turned off for `--read-all`. That is done in
/// the policy's text, so an engine without them still builds this: it gets the policy as written,
/// which reads everything already.
fn load_policy(args: &Args, text: &str) -> Policy {
    if args.read_all {
        let off = text.replacen("\n[detect]\n", "\n[detect]\ntemplate_cache = 0\ngate = { known_after = 0 }\n", 1);
        match Policy::parse(&off) {
            Ok(p) if off != text => return p,
            _ => eprintln!("eval: this engine takes no template_cache or gate settings; using the policy as written"),
        }
    }
    Policy::parse(text).unwrap_or_else(|e| fail(&format!("{}: {e}", args.policy)))
}

fn pct(x: f64) -> String {
    format!("{:5.1}%", x * 100.0)
}

fn report(args: &Args, detector: &Detector, s: &Score, rate: f64, seconds: f64, load: f64) {
    let o = &s.overall;
    println!("QEDact detection on {}", args.corpus);
    println!("policy {}, models {}", args.policy, detector.model_names().join(" + "));
    if let Some(c) = &args.category {
        println!("category {c}");
    }
    if args.read_all {
        println!("every text read by the models: template cache and gate off");
    }
    if let Some(w) = &args.warmup {
        println!("warmed up on {w}");
    }
    println!("{} texts ({} with PHI, {} negative), {} labeled values", s.texts, s.texts - s.negatives, s.negatives, o.values);
    println!();
    println!("  leak rate            {}   {} of {} values not fully redacted", pct(o.leak_rate()), o.partial + o.missed, o.values);
    println!("    missed outright    {}", pct(o.missed_rate()));
    println!("    partly covered     {}", pct(o.partial_rate()));
    println!("  character recall     {}", pct(o.char_recall()));
    println!("  type accuracy        {}   of fully covered values", pct(o.type_accuracy()));
    let date = s.date_alarms();
    println!(
        "  false alarms         {:6.1} per 1000 texts   ({:.1} of them DATE_TIME, {:.1} the rest)",
        s.per_1000(s.alarms),
        s.per_1000(date),
        s.per_1000(s.alarms - date)
    );
    println!(
        "  negatives with a hit {}   {}, not counting DATE_TIME",
        pct(s.negative_share(s.negatives_hit)),
        pct(s.negative_share(s.negatives_hit_not_date)).trim()
    );
    println!("  throughput           {:6.1} texts/s   ({} texts in {:.1} s of detection; models loaded in {:.1} s)", rate, s.texts, seconds, load);

    println!();
    println!("  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}", "by entity", "values", "leak", "missed", "partial", "chars", "type ok");
    let mut entities: Vec<(&String, &Counts)> = s.by_entity.iter().collect();
    entities.sort_by(|a, b| b.1.values.cmp(&a.1.values).then(a.0.cmp(b.0)));
    for (e, c) in entities {
        println!(
            "  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}",
            e,
            c.values,
            pct(c.leak_rate()),
            pct(c.missed_rate()),
            pct(c.partial_rate()),
            pct(c.char_recall()),
            pct(c.type_accuracy())
        );
    }

    println!();
    println!("  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12}", "by category", "texts", "values", "leak", "partial", "chars", "alarms/1000");
    for (cat, n) in &s.category_texts {
        let c = s.by_category.get(cat).cloned().unwrap_or_default();
        let alarms = s.alarms_by_category.get(cat).copied().unwrap_or(0);
        let leak = if c.values == 0 { "     -".to_string() } else { pct(c.leak_rate()) };
        let partial = if c.values == 0 { "     -".to_string() } else { pct(c.partial_rate()) };
        let chars = if c.values == 0 { "     -".to_string() } else { pct(c.char_recall()) };
        println!("  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12.1}", cat, n, c.values, leak, partial, chars, alarms as f64 * 1000.0 / *n as f64);
    }

    if !s.by_origin.is_empty() {
        println!();
        println!("  {:<32} {:>6} {:>7} {:>7} {:>8}", "names by origin", "values", "leak", "partial", "chars");
        for (origin, c) in &s.by_origin {
            println!("  {:<32} {:>6} {:>7} {:>7} {:>8}", origin, c.values, pct(c.leak_rate()), pct(c.partial_rate()), pct(c.char_recall()));
        }
    }

    println!();
    println!("  {:<32} {:>8} {:>12} {:>16}", "false alarms by hit entity", "hits", "per 1000", "negatives with");
    let mut alarms: Vec<(&String, &usize)> = s.alarms_by_entity.iter().collect();
    alarms.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (e, n) in alarms {
        let neg = s.negatives_hit_by_entity.get(e).copied().unwrap_or(0);
        println!("  {:<32} {:>8} {:>12.1} {:>16}", e, n, s.per_1000(*n), pct(s.negative_share(neg)));
    }

    if !s.confusion.is_empty() {
        println!();
        println!("  covered under another entity (label -> hit)");
        let mut pairs: Vec<(&(String, String), &usize)> = s.confusion.iter().collect();
        pairs.sort_by(|a, b| b.1.cmp(a.1));
        for ((label, hit), n) in pairs.into_iter().take(12) {
            println!("    {:<30} -> {:<30} {:>5}", label, hit, n);
        }
    }
}

/// The text around `start..end`, the span marked, on one line.
fn marked(text: &str, start: usize, end: usize) -> String {
    let mut from = start.saturating_sub(80);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (end + 80).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let flat = |s: &str| s.replace('\n', "⏎").replace('\t', " ");
    format!(
        "{}{}⟦{}⟧{}{}",
        if from > 0 { "…" } else { "" },
        flat(&text[from..start]),
        flat(&text[start..end]),
        flat(&text[end..to]),
        if to < text.len() { "…" } else { "" }
    )
}

fn sample<T: Clone>(list: &[T], n: usize) -> Vec<T> {
    if list.len() <= n {
        return list.to_vec();
    }
    (0..n).map(|i| list[i * list.len() / n].clone()).collect()
}

fn show_misses(s: &Score, items: &[Item], hits: &[Vec<Hit>], n: usize) {
    println!();
    println!("Sample leaks ({} of {}):", n.min(s.misses.len()), s.misses.len());
    for m in sample(&s.misses, n) {
        let item = &items[m.item];
        let span = &item.spans[m.span];
        println!("  [{}] {} {}: {}", item.id, span.entity, m.outcome.name(), marked(&item.text, span.start, span.end));
        let near: Vec<String> = hits[m.item]
            .iter()
            .filter(|h| h.start < span.end + 80 && h.end + 80 > span.start)
            .map(|h| format!("{:?} {} {:.2} {}", &item.text[h.start..h.end], h.entity, h.score, h.detector))
            .collect();
        if !near.is_empty() {
            println!("      hits nearby: {}", near.join("; "));
        }
    }
    println!();
    println!("Sample false alarms ({} of {}):", n.min(s.alarm_list.len()), s.alarm_list.len());
    for a in sample(&s.alarm_list, n) {
        let item = &items[a.item];
        println!("  [{}] {} {:.2} {}: {}", item.id, a.hit.entity, a.hit.score, a.hit.detector, marked(&item.text, a.hit.start, a.hit.end));
    }
}

fn num(x: f64) -> Value {
    Value::Number(format!("{:.4}", x))
}

fn int(n: usize) -> Value {
    Value::Number(n.to_string())
}

fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn counts(c: &Counts) -> Vec<(&'static str, Value)> {
    vec![
        ("values", int(c.values)),
        ("leak_rate", num(c.leak_rate())),
        ("missed_rate", num(c.missed_rate())),
        ("partial_rate", num(c.partial_rate())),
        ("char_recall", num(c.char_recall())),
        ("type_accuracy", num(c.type_accuracy())),
    ]
}

fn summarize(args: &Args, detector: &Detector, s: &Score, rate: f64) -> Value {
    let o = &s.overall;
    let date = s.date_alarms();
    let mut overall = counts(o);
    overall.extend(vec![
        ("false_alarms_per_1000", num(s.per_1000(s.alarms))),
        ("false_alarms_per_1000_not_date", num(s.per_1000(s.alarms - date))),
        ("date_false_alarms_per_1000", num(s.per_1000(date))),
        ("negatives_with_hit", num(s.negative_share(s.negatives_hit))),
        ("negatives_with_hit_not_date", num(s.negative_share(s.negatives_hit_not_date))),
        ("texts_per_second", num(rate)),
    ]);
    let by_entity = s.by_entity.iter().map(|(e, c)| (e.clone(), obj(counts(c)))).collect();
    let mut by_category = Vec::new();
    for (cat, n) in &s.category_texts {
        let c = s.by_category.get(cat).cloned().unwrap_or_default();
        let alarms = s.alarms_by_category.get(cat).copied().unwrap_or(0);
        let mut m = vec![("texts", int(*n))];
        m.extend(counts(&c));
        m.push(("false_alarms_per_1000", num(alarms as f64 * 1000.0 / *n as f64)));
        by_category.push((cat.clone(), obj(m)));
    }
    let by_origin = s.by_origin.iter().map(|(e, c)| (e.clone(), obj(counts(c)))).collect();
    let mut alarms = Vec::new();
    for (e, n) in &s.alarms_by_entity {
        let neg = s.negatives_hit_by_entity.get(e).copied().unwrap_or(0);
        alarms.push((e.clone(), obj(vec![("hits", int(*n)), ("per_1000", num(s.per_1000(*n))), ("negatives_with", num(s.negative_share(neg)))])));
    }
    obj(vec![
        ("corpus", Value::String(args.corpus.clone())),
        ("policy", Value::String(args.policy.clone())),
        ("models", Value::Array(detector.model_names().into_iter().map(Value::String).collect())),
        ("category", args.category.clone().map(Value::String).unwrap_or(Value::Null)),
        ("read_all", Value::Bool(args.read_all)),
        ("warmup", args.warmup.clone().map(Value::String).unwrap_or(Value::Null)),
        ("texts", int(s.texts)),
        ("negatives", int(s.negatives)),
        ("overall", obj(overall)),
        ("by_entity", Value::Object(by_entity)),
        ("by_category", Value::Object(by_category)),
        ("by_origin", Value::Object(by_origin)),
        ("false_alarms", Value::Object(alarms)),
    ])
}

/// JSON with nesting on its own lines, and objects of plain values on one line.
fn pretty(out: &mut String, v: &Value, depth: usize) {
    let flat = |v: &Value| match v {
        Value::Object(m) => m.iter().all(|(_, x)| !matches!(x, Value::Object(_) | Value::Array(_))),
        _ => true,
    };
    match v {
        Value::Object(members) if !flat(v) => {
            out.push_str("{\n");
            for (i, (k, x)) in members.iter().enumerate() {
                out.push_str(&"  ".repeat(depth + 1));
                json::write_string(out, k);
                out.push_str(": ");
                pretty(out, x, depth + 1);
                if i + 1 < members.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
        _ => json::write(out, v),
    }
}

fn get<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut at = v;
    for p in path {
        at = at.get(p)?;
    }
    Some(at)
}

fn keys(v: &Value, path: &[&str]) -> BTreeSet<String> {
    match get(v, path) {
        Some(Value::Object(m)) => m.iter().map(|(k, _)| k.clone()).collect(),
        _ => BTreeSet::new(),
    }
}

/// One line of a comparison: a rate in percent, or a number.
fn delta_line(label: &str, before: Option<f64>, after: Option<f64>, rate: bool, higher_better: bool) {
    let show = |x: Option<f64>| match x {
        None => "-".to_string(),
        Some(x) if rate => format!("{:.1}%", x * 100.0),
        Some(x) => format!("{:.1}", x),
    };
    let change = match (before, after) {
        (Some(b), Some(a)) => {
            let d = a - b;
            let shown = if rate { format!("{:+.1} pp", d * 100.0) } else if b != 0.0 { format!("{:+.1}%", d / b * 100.0) } else { format!("{:+.1}", d) };
            let small = if rate { d.abs() < 0.0005 } else { d.abs() < 1e-9 || (b != 0.0 && (d / b).abs() < 0.005) };
            if small {
                "=".to_string()
            } else {
                let arrow = if d > 0.0 { "↑" } else { "↓" };
                let verdict = if (d > 0.0) == higher_better { "better" } else { "worse" };
                format!("{arrow} {shown}  {verdict}")
            }
        }
        _ => "new".to_string(),
    };
    println!("  {:<40} {:>9} {:>9}   {}", label, show(before), show(after), change);
}

fn compare(path: &str, before: &Value, after: &Value) {
    let f = |v: &Value, p: &[&str]| get(v, p).and_then(|x| x.as_f64());
    println!();
    println!("Compared with {path}");
    println!("  {:<40} {:>9} {:>9}", "", "before", "after");
    let lines: [(&str, &str, bool, bool); 11] = [
        ("leak rate", "leak_rate", true, false),
        ("  missed", "missed_rate", true, false),
        ("  partial", "partial_rate", true, false),
        ("character recall", "char_recall", true, true),
        ("type accuracy", "type_accuracy", true, true),
        ("false alarms per 1000 texts", "false_alarms_per_1000", false, false),
        ("  not DATE_TIME", "false_alarms_per_1000_not_date", false, false),
        ("  DATE_TIME", "date_false_alarms_per_1000", false, false),
        ("negatives with a hit", "negatives_with_hit", true, false),
        ("  not DATE_TIME", "negatives_with_hit_not_date", true, false),
        ("texts per second", "texts_per_second", false, true),
    ];
    for (label, key, rate, higher) in lines {
        delta_line(label, f(before, &["overall", key]), f(after, &["overall", key]), rate, higher);
    }
    for (section, title) in [("by_entity", "leak rate by entity"), ("by_category", "leak rate by category"), ("by_origin", "leak rate by name origin")] {
        println!("  {title}");
        let names: BTreeSet<String> = keys(before, &[section]).union(&keys(after, &[section])).cloned().collect();
        for name in names {
            let values = f(after, &[section, &name, "values"]).or_else(|| f(before, &[section, &name, "values"])).unwrap_or(0.0);
            if values == 0.0 {
                continue;
            }
            delta_line(&format!("  {name}"), f(before, &[section, &name, "leak_rate"]), f(after, &[section, &name, "leak_rate"]), true, false);
        }
    }
    println!("  false alarms per 1000 texts, by category");
    let cats: BTreeSet<String> = keys(before, &["by_category"]).union(&keys(after, &["by_category"])).cloned().collect();
    for name in cats {
        delta_line(
            &format!("  {name}"),
            f(before, &["by_category", &name, "false_alarms_per_1000"]),
            f(after, &["by_category", &name, "false_alarms_per_1000"]),
            false,
            false,
        );
    }
    println!("  false alarms per 1000 texts, by hit entity");
    let ents: BTreeSet<String> = keys(before, &["false_alarms"]).union(&keys(after, &["false_alarms"])).cloned().collect();
    for name in ents {
        let b = f(before, &["false_alarms", &name, "per_1000"]).or(Some(0.0));
        let a = f(after, &["false_alarms", &name, "per_1000"]).or(Some(0.0));
        delta_line(&format!("  {name}"), b, a, false, false);
    }
}
