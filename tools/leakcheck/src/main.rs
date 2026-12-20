//! Searches Tempo and Loki for the PHI a generator run planted.
//!
//! The run's patients come from the `synth` crate, so every planted value can be rebuilt from
//! the run id. The checker finds the run by `service.instance.id = run-<run id>`, fetches every
//! trace and log line, and searches the JSON for each value. It reports how many values of each
//! kind got through and the fields they came through, whether text that isn't PHI arrived intact,
//! and the findings qedact reported for the run.
//!
//! Exit status: 0 if the run's data arrived and nothing leaked, 1 if something leaked, and 2 if
//! the data never arrived, since an empty backend would otherwise pass.

use std::collections::{BTreeMap, BTreeSet};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::Parser;
use serde_json::Value;
use synth::{HOSTILE_BASE, KEEP, Kind, Patient, TRICKS};

#[derive(Parser)]
#[command(about = "Search Tempo and Loki for the PHI a generator run planted")]
struct Args {
    /// The run id that the generator printed.
    #[arg(long, env = "RUN_ID")]
    run_id: String,
    /// Patients per batch in the run.
    #[arg(long, env = "PATIENTS", default_value_t = 5)]
    patients: u32,
    /// Batches in the run.
    #[arg(long, default_value_t = 1)]
    batches: u64,
    /// The run also sent the generator's hostile tricks.
    #[arg(long, env = "HOSTILE")]
    hostile: bool,
    #[arg(long, env = "TEMPO_URL", default_value = "http://localhost:3200")]
    tempo: String,
    #[arg(long, env = "LOKI_URL", default_value = "http://localhost:3100")]
    loki: String,
    /// Seconds to wait for the run's traces and logs to show up.
    #[arg(long, env = "LEAKCHECK_TIMEOUT", default_value_t = 120)]
    timeout: u64,
}

/// A planted value, and what to call it in the report.
struct Needle {
    value: String,
    kind: Kind,
    trick: Option<&'static str>,
}

fn main() {
    let args = Args::parse();
    let run = args.run_id.to_lowercase();
    let run_bits = u32::from_str_radix(&run, 16).unwrap_or_else(|_| {
        eprintln!("run id must be eight hex digits");
        std::process::exit(2)
    });

    let mut needles = Vec::new();
    for batch in 0..args.batches {
        let mut patients: Vec<(Patient, Option<&'static str>)> = (0..args.patients)
            .map(|i| (Patient::new(run_bits, batch, i), None))
            .collect();
        if args.hostile {
            patients.extend(TRICKS.iter().enumerate().map(|(t, trick)| {
                (
                    Patient::new(run_bits, batch, HOSTILE_BASE + t as u32),
                    Some(*trick),
                )
            }));
        }
        for (p, trick) in patients {
            for (kind, value) in p.identifiers() {
                // A hostile trick plants one value of its patient.
                let planted = match trick.map(synth::trick_plants) {
                    None => true,
                    Some(Kind::Name) => matches!(kind, Kind::Name | Kind::Surname),
                    Some(k) => k == kind,
                };
                if planted {
                    needles.push(Needle { value, kind, trick });
                }
            }
        }
    }

    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    let (traces, logs) = loop {
        let traces = fetch_traces(&args.tempo, &run);
        let logs = fetch_logs(
            &args.loki,
            &format!("{{service_instance_id=\"run-{run}\"}}"),
        );
        match (&traces, &logs) {
            (Ok(t), Ok(l)) if !t.is_empty() && !l.is_empty() => break (traces, logs),
            _ if Instant::now() >= deadline => break (traces, logs),
            _ => thread::sleep(Duration::from_secs(2)),
        }
    };

    let mut search = Search::new(&needles);
    let mut missing = false;
    for (signal, fetched) in [("traces", traces), ("logs", logs)] {
        match fetched {
            Ok(docs) if docs.is_empty() => {
                println!("{signal}: none arrived for run-{run}");
                missing = true;
            }
            Ok(docs) => {
                for doc in &docs {
                    search.walk(doc, signal);
                }
                println!("{signal}: {} documents", docs.len());
            }
            Err(e) => {
                println!("{signal}: {e}");
                missing = true;
            }
        }
    }

    println!("\nPlanted values that reached the backend:");
    let mut by_kind: BTreeMap<Kind, (usize, usize)> = BTreeMap::new();
    for (i, n) in needles.iter().enumerate() {
        let e = by_kind.entry(n.kind).or_default();
        e.0 += 1;
        if search.leaked.contains(&i) {
            e.1 += 1;
        }
    }
    for (kind, (planted, leaked)) in &by_kind {
        let mark = if *leaked == 0 { "  " } else { "✗ " };
        println!("  {mark}{:<24} {leaked:>3} of {planted:>3}", kind.label());
    }

    if !search.fields.is_empty() {
        println!("\nLEAKED through:");
        for ((field, what), count) in &search.fields {
            println!("  {count:>4}  {}  ({what})", collapse(field));
        }
    }

    println!("\nText that isn't PHI, which should arrive intact:");
    for keep in KEEP {
        let mark = if search.kept.contains(keep) {
            "  kept     "
        } else {
            "  MISSING  "
        };
        println!("{mark}{keep}");
    }

    let findings = fetch_logs(
        &args.loki,
        &format!("{{service_name=\"qedact\"}} | qedact_source_instance=\"run-{run}\""),
    );
    match findings {
        Ok(streams) => {
            let mut by_entity: BTreeMap<String, u64> = BTreeMap::new();
            for s in &streams {
                let entity = s["labels"]["qedact_entity"]
                    .as_str()
                    .unwrap_or("?")
                    .to_owned();
                for line in s["body"].as_array().into_iter().flatten() {
                    // "redacted <count> <ENTITY> in ...", or "found ..." in flag mode
                    let count = line[1]
                        .as_str()
                        .and_then(|b| b.split_whitespace().nth(1))
                        .and_then(|c| c.parse::<u64>().ok())
                        .unwrap_or(1);
                    *by_entity.entry(entity.clone()).or_default() += count;
                }
            }
            if by_entity.is_empty() {
                println!("\nqedact reported no findings for this run.");
            } else {
                println!("\nqedact's findings for this run, by entity:");
                for (entity, count) in &by_entity {
                    println!("  {count:>5}  {entity}");
                }
            }
        }
        Err(e) => println!("\nqedact's findings: {e}"),
    }

    let verdict = match (search.fields.is_empty(), missing) {
        (_, true) => (
            "FAIL: the run's data didn't arrive, so nothing was checked",
            2,
        ),
        (false, false) => ("FAIL: planted PHI reached the backend", 1),
        (true, false) => (
            "PASS: data arrived and no planted PHI reached the backend",
            0,
        ),
    };
    println!("\n{}", verdict.0);
    std::process::exit(verdict.1);
}

struct Search<'a> {
    needles: &'a [Needle],
    /// Indexes of the needles found.
    leaked: BTreeSet<usize>,
    /// (field, what) to how many times.
    fields: BTreeMap<(String, String), usize>,
    kept: BTreeSet<&'static str>,
}

impl<'a> Search<'a> {
    fn new(needles: &'a [Needle]) -> Self {
        Search {
            needles,
            leaked: BTreeSet::new(),
            fields: BTreeMap::new(),
            kept: BTreeSet::new(),
        }
    }

    /// Records each string under `node` that holds a planted value, by the field it was found
    /// in. An object with a string `key`, like an OTLP attribute, names the field by that key.
    fn walk(&mut self, node: &Value, path: &str) {
        match node {
            Value::String(text) => {
                for keep in KEEP {
                    if text.contains(keep) {
                        self.kept.insert(keep);
                    }
                }
                for (i, n) in self.needles.iter().enumerate() {
                    if contains_word(text, &n.value) {
                        self.leaked.insert(i);
                        let what = match n.trick {
                            Some(t) => format!("{}, hostile: {t}", n.kind.label()),
                            None => n.kind.label().to_owned(),
                        };
                        *self.fields.entry((path.to_owned(), what)).or_default() += 1;
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.walk(item, path);
                }
            }
            Value::Object(fields) => {
                let named = match fields.get("key") {
                    Some(Value::String(key)) => format!("{path}[{key}]"),
                    _ => path.to_owned(),
                };
                for (name, value) in fields {
                    if name == "key" {
                        continue;
                    }
                    // OTLP JSON's wrappers say nothing about where a value came from.
                    let skip = matches!(
                        name.as_str(),
                        "value" | "stringValue" | "values" | "arrayValue" | "kvlistValue"
                    );
                    let next = if skip {
                        named.clone()
                    } else {
                        format!("{named}.{name}")
                    };
                    self.walk(value, &next);
                }
            }
            _ => {}
        }
    }
}

/// Whether `needle` is in `text` as a whole word: not inside a longer word or number, so a ZIP
/// code isn't found inside a timestamp.
fn contains_word(text: &str, needle: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(needle).any(|(at, _)| {
        !word(text[..at].chars().next_back()) && !word(text[at + needle.len()..].chars().next())
    })
}

/// Every trace of the run, as Tempo returns it.
fn fetch_traces(tempo: &str, run: &str) -> Result<Vec<Value>, String> {
    let (start, end) = window();
    let query = format!("{{ resource.service.instance.id = \"run-{run}\" }}");
    let found = get_json(
        &format!("{tempo}/api/search"),
        &[
            ("q", &query),
            ("limit", "1000"),
            ("start", &start.to_string()),
            ("end", &end.to_string()),
        ],
    )?;
    let ids: Vec<&str> = found["traces"]
        .as_array()
        .map(|all| all.iter().filter_map(|t| t["traceID"].as_str()).collect())
        .unwrap_or_default();
    ids.iter()
        .map(|id| get_json(&format!("{tempo}/api/traces/{id}"), &[]))
        .collect()
}

/// Every log stream a LogQL query selects, with its labels, structured metadata and lines.
fn fetch_logs(loki: &str, query: &str) -> Result<Vec<Value>, String> {
    let (start, end) = window();
    let found = get_json(
        &format!("{loki}/loki/api/v1/query_range"),
        &[
            ("query", query),
            ("limit", "5000"),
            ("start", &format!("{start}000000000")),
            ("end", &format!("{end}000000000")),
        ],
    )?;
    // A stream's labels hold indexed attributes and structured metadata, and its lines hold the
    // log bodies. Renamed so the report says which.
    let streams = found["data"]["result"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(streams
        .into_iter()
        .map(|s| serde_json::json!({ "labels": s["stream"], "body": s["values"] }))
        .collect())
}

/// The last hour, in seconds since the epoch, with a minute's slack for clock skew.
fn window() -> (u64, u64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_secs();
    (now - 3600, now + 60)
}

fn get_json(url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let mut request = ureq::get(url);
    for (k, v) in query {
        request = request.query(*k, *v);
    }
    let body = request
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("GET {url}: {e}"))?;
    // Hostile input nests deeply, past serde_json's default limit of 128.
    let mut reader = serde_json::Deserializer::from_str(&body);
    reader.disable_recursion_limit();
    serde::Deserialize::deserialize(&mut reader).map_err(|e| format!("GET {url}: not JSON: {e}"))
}

/// Writes a run of the same `[key]` once, with its count: `a[mrn][mrn][mrn]` is `a[mrn]×3`.
fn collapse(path: &str) -> String {
    // Split into bracketed keys and the text between them.
    let mut parts: Vec<&str> = Vec::new();
    let mut rest = path;
    while let Some(start) = rest.find('[') {
        let Some(end) = rest[start..].find(']').map(|e| start + e + 1) else {
            break;
        };
        parts.extend(
            [&rest[..start], &rest[start..end]]
                .into_iter()
                .filter(|p| !p.is_empty()),
        );
        rest = &rest[end..];
    }
    parts.push(rest);

    let mut out = String::new();
    let mut i = 0;
    while i < parts.len() {
        let mut run = 1;
        while parts[i].starts_with('[') && parts.get(i + run) == Some(&parts[i]) {
            run += 1;
        }
        out.push_str(parts[i]);
        if run > 1 {
            out.push_str(&format!("×{run}"));
        }
        i += run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::collapse;

    #[test]
    fn needles_match_whole_words() {
        use super::contains_word;
        assert!(contains_word("zip 97024.", "97024"));
        assert!(!contains_word("1797024301", "97024"));
        assert!(contains_word("for Ada Okafor (MRN", "Ada Okafor"));
        assert!(!contains_word("Okafors", "Okafor"));
    }

    #[test]
    fn collapses_runs_of_one_key() {
        assert_eq!(collapse("a[x][mrn][mrn][mrn].b  (t)"), "a[x][mrn]×3.b  (t)");
        assert_eq!(collapse("spans.name"), "spans.name");
        assert_eq!(collapse("a[k][j][k]"), "a[k][j][k]");
    }
}
