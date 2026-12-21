use std::collections::BTreeMap;

use cli::{fail, workspace_path, Flags};
use evaluation::corpus::{generate, to_json, Item, Split};

const USAGE: &str = "make_corpus [--out DIR] [--check]

Writes demo/eval/corpus/dev.jsonl and test.jsonl from their seeds, or with --check, fails if the
files there differ from what the seeds give.";

const SPLITS: [(Split, u64, usize); 2] = [(Split::Dev, 0x5EED_0DE5, 1000), (Split::Test, 0x5EED_7E57, 2000)];

struct CategoryTally {
    texts: usize,
    required_values: usize,
}

fn main() {
    let mut folder = "demo/eval/corpus".to_string();
    let mut check_only = false;
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--out" => folder = flags.value(&flag),
            "--check" => check_only = true,
            _ => flags.unknown(&flag),
        }
    }
    let folder = workspace_path(&folder);
    let mut any_differ = false;
    for (split, seed, texts) in SPLITS {
        let items = generate(split, seed, texts);
        let lines: String = items.iter().map(|item| to_json(item) + "\n").collect();
        let path = format!("{folder}/{}.jsonl", split.name());
        if check_only {
            if std::fs::read_to_string(&path).unwrap_or_default() == lines {
                println!("{path}: same as its seed gives");
            } else {
                eprintln!("{path} differs from what its seed gives");
                any_differ = true;
            }
        } else {
            std::fs::write(&path, &lines).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
            print_tally(&path, &items);
        }
    }
    if any_differ {
        std::process::exit(1);
    }
}

fn print_tally(path: &str, items: &[Item]) {
    let mut tallies: BTreeMap<&str, CategoryTally> = BTreeMap::new();
    for item in items {
        let tally = tallies.entry(&item.category).or_insert(CategoryTally { texts: 0, required_values: 0 });
        tally.texts += 1;
        tally.required_values += item.spans.iter().filter(|span| !span.optional).count();
    }
    let values: usize = tallies.values().map(|tally| tally.required_values).sum();
    println!("{path}: {} texts, {values} labeled values", items.len());
    for (category, tally) in &tallies {
        println!("  {category:<15} {:>5} texts {:>6} values", tally.texts, tally.required_values);
    }
}
