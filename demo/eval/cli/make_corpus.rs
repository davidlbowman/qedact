//! Writes the evaluation corpus, `dev.jsonl` and `test.jsonl`, from fixed seeds.
//!
//! `make_corpus [--out DIR] [--check]`. The default folder is `demo/eval/corpus`, under the
//! workspace when run by `bazel run`. `--check` writes nothing, and fails if the files there
//! differ from what the seeds give.

use std::collections::BTreeMap;

use evaluation::corpus::{generate, to_json, Split};

const DEV_SEED: u64 = 0x5EED_0DE5;
const TEST_SEED: u64 = 0x5EED_7E57;
const DEV_TEXTS: usize = 1000;
const TEST_TEXTS: usize = 2000;

fn fail(message: &str) -> ! {
    eprintln!("make_corpus: {message}");
    std::process::exit(2)
}

fn main() {
    let mut out = "demo/eval/corpus".to_string();
    let mut check = false;
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--out" => out = it.next().unwrap_or_else(|| fail("--out needs a folder")),
            "--check" => check = true,
            "-h" | "--help" => {
                println!("make_corpus [--out DIR] [--check]");
                return;
            }
            _ => fail(&format!("unknown flag {flag}")),
        }
    }
    if !out.starts_with('/') {
        if let Ok(root) = std::env::var("BUILD_WORKSPACE_DIRECTORY") {
            out = format!("{root}/{out}");
        }
    }
    let mut differs = false;
    for (split, seed, total) in [(Split::Dev, DEV_SEED, DEV_TEXTS), (Split::Test, TEST_SEED, TEST_TEXTS)] {
        let items = generate(split, seed, total);
        let mut text = String::new();
        let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for item in &items {
            text.push_str(&to_json(item));
            text.push('\n');
            let c = counts.entry(item.category.clone()).or_insert((0, 0));
            c.0 += 1;
            c.1 += item.spans.iter().filter(|s| !s.optional).count();
        }
        let path = format!("{out}/{}.jsonl", split.name());
        if check {
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            if old != text {
                eprintln!("{path} differs from what its seed gives");
                differs = true;
            } else {
                println!("{path}: same as its seed gives");
            }
        } else {
            std::fs::write(&path, &text).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
            let values: usize = counts.values().map(|c| c.1).sum();
            println!("{path}: {} texts, {values} labeled values", items.len());
            for (category, (n, v)) in &counts {
                println!("  {category:<15} {n:>5} texts {v:>6} values");
            }
        }
    }
    if differs {
        std::process::exit(1);
    }
}
