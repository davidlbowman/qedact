use std::collections::BTreeMap;

use cli::{fail, workspace_path, Flags};
use evaluation::corpus::{generate, generate_attacks, generate_attributes, generate_chat_secrets, generate_languages, generate_lookalikes, generate_prompts, generate_replies, generate_secrets, generate_stream, generate_tool_definitions, Split};
use evaluation::item::{to_json_lines, Item};

const USAGE: &str = "make_corpus [--out DIR] [--check]
make_corpus --stream dev|test --texts N --out FILE
make_corpus --secrets [--out DIR]

Writes tools/eval/corpus/dev.jsonl and test.jsonl from their seeds, and the chat prompt corpus
prompts-*.jsonl, the span attribute corpus attributes-*.jsonl, and the corpus of tool definitions,
metadata and tool results tools-*.jsonl from theirs, or with --check, fails if the files there
differ from what the seeds give. attacks-*.jsonl holds labeled texts disguised in each way of
attacks.rs, and languages-*.jsonl texts in other languages, and replies-*.jsonl the short
answers people type in a chat. The held-out sets use test's templates with names of their own.
With --stream, writes N texts of one split's templates
in shuffled order instead, so each template comes back many times with new values, as telemetry
does: a benchmark for what the detector learns from repetition. With --secrets, writes only
secrets-*.jsonl, made-up passwords and keys, and chat-secrets-*.jsonl, door codes, passphrases
and logins as people share them, and lookalikes-*.jsonl, hashes and ids that only look secret.
Git ignores them all: they look real enough for a secret scanner to refuse a push.";

type Generator = fn(Split, u64, usize) -> Vec<Item>;

const SPLITS: [(&str, Generator, Split, u64, usize); 18] = [
    ("", generate, Split::Dev, 0x5EED_0DE5, 1000),
    ("", generate, Split::Test, 0x5EED_7E57, 2000),
    ("prompts-", generate_prompts, Split::Dev, 0x5EED_C4A7_0DE5, 600),
    ("prompts-", generate_prompts, Split::Test, 0x5EED_C4A7_7E57, 1200),
    ("attributes-", generate_attributes, Split::Dev, 0x5EED_A778_0DE5, 600),
    ("attributes-", generate_attributes, Split::Test, 0x5EED_A778_7E57, 1200),
    ("tools-", generate_tool_definitions, Split::Dev, 0x5EED_7001_0DE5, 600),
    ("tools-", generate_tool_definitions, Split::Test, 0x5EED_7001_7E57, 1200),
    ("", generate, Split::HeldOut, 0x5EED_4E1D, 4000),
    ("prompts-", generate_prompts, Split::HeldOut, 0x5EED_C4A7_4E1D, 2000),
    ("attributes-", generate_attributes, Split::HeldOut, 0x5EED_A778_4E1D, 1500),
    ("tools-", generate_tool_definitions, Split::HeldOut, 0x5EED_7001_4E1D, 1500),
    ("attacks-", generate_attacks, Split::Dev, 0x5EED_A77A_0DE5, 100),
    ("attacks-", generate_attacks, Split::Test, 0x5EED_A77A_7E57, 100),
    ("languages-", generate_languages, Split::Dev, 0x5EED_1A46_0DE5, 600),
    ("languages-", generate_languages, Split::Test, 0x5EED_1A46_7E57, 1200),
    ("replies-", generate_replies, Split::Dev, 0x5EED_4E91_0DE5, 350),
    ("replies-", generate_replies, Split::Test, 0x5EED_4E91_7E57, 700),
];
const SECRETS: [(&str, Generator, Split, u64, usize); 6] = [
    ("secrets-", generate_secrets, Split::Dev, 0x5EED_5EC4_0DE5, 600),
    ("secrets-", generate_secrets, Split::Test, 0x5EED_5EC4_7E57, 1200),
    ("chat-secrets-", generate_chat_secrets, Split::Dev, 0x5EED_C0DE_0DE5, 800),
    ("chat-secrets-", generate_chat_secrets, Split::Test, 0x5EED_C0DE_7E57, 1600),
    ("lookalikes-", generate_lookalikes, Split::Dev, 0x5EED_A11C_0DE5, 300),
    ("lookalikes-", generate_lookalikes, Split::Test, 0x5EED_A11C_7E57, 600),
];
const STREAM_SEEDS: [(Split, u64); 2] = [(Split::Dev, 0x5743_0DE5), (Split::Test, 0x5743_7E57)];
const DEFAULT_STREAM_TEXTS: usize = 10_000;

struct CategoryTally {
    texts: usize,
    required_values: usize,
}

fn main() {
    let mut out: Option<String> = None;
    let mut check_only = false;
    let mut secrets_only = false;
    let mut stream: Option<Split> = None;
    let mut stream_texts = DEFAULT_STREAM_TEXTS;
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--out" => out = Some(flags.value(&flag)),
            "--check" => check_only = true,
            "--secrets" => secrets_only = true,
            "--stream" => {
                stream = match flags.value(&flag).as_str() {
                    "dev" => Some(Split::Dev),
                    "test" => Some(Split::Test),
                    _ => fail("--stream takes dev or test"),
                }
            }
            "--texts" => stream_texts = flags.number(&flag),
            _ => flags.unknown(&flag),
        }
    }
    if let Some(split) = stream {
        let path = workspace_path(&out.unwrap_or_else(|| fail("--stream needs --out FILE")));
        write_stream(split, stream_texts, &path);
        return;
    }
    let folder = workspace_path(&out.unwrap_or_else(|| "tools/eval/corpus".to_string()));
    if secrets_only {
        for (prefix, generator, split, seed, texts) in SECRETS {
            write_corpus(&format!("{folder}/{prefix}{}.jsonl", split.name()), &generator(split, seed, texts));
        }
        return;
    }
    let mut any_differ = false;
    for (prefix, generator, split, seed, texts) in SPLITS {
        let items = generator(split, seed, texts);
        let path = format!("{folder}/{prefix}{}.jsonl", split.name());
        if check_only {
            if std::fs::read_to_string(&path).unwrap_or_default() == to_json_lines(&items) {
                println!("{path}: same as its seed gives");
            } else {
                eprintln!("{path} differs from what its seed gives");
                any_differ = true;
            }
        } else {
            write_corpus(&path, &items);
        }
    }
    if any_differ {
        std::process::exit(1);
    }
}

fn write_stream(split: Split, texts: usize, path: &str) {
    let seed = STREAM_SEEDS.iter().find(|(seeded, _)| *seeded == split).map(|(_, seed)| *seed).unwrap_or_else(|| fail("no stream seed"));
    write_corpus(path, &generate_stream(split, seed, texts));
}

fn write_corpus(path: &str, items: &[Item]) {
    std::fs::write(path, to_json_lines(items)).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
    print_tally(path, items);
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
