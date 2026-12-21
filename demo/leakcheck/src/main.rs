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

use http::{Client, Headers, Url};
use json::Value;
use synth::{Kind, Patient, HOSTILE_BASE, KEEP, TRICKS};

const USAGE: &str = "leakcheck --run-id HEX8 [--patients N] [--batches N] [--hostile] [--tempo URL] [--loki URL] [--timeout SECONDS]

Searches Tempo and Loki for the PHI a generator run planted. The environment can also set
RUN_ID, PATIENTS, HOSTILE, TEMPO_URL, LOKI_URL and LEAKCHECK_TIMEOUT.";

struct Args {
    run_id: String,
    patients: u32,
    batches: u64,
    hostile: bool,
    tempo: String,
    loki: String,
    timeout: u64,
}

fn fail(message: &str) -> ! {
    eprintln!("leakcheck: {message}");
    std::process::exit(2)
}

fn args() -> Args {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let mut a = Args {
        run_id: env("RUN_ID").unwrap_or_default(),
        patients: env("PATIENTS").and_then(|v| v.parse().ok()).unwrap_or(5),
        batches: 1,
        hostile: env("HOSTILE").map_or(false, |v| v != "0" && v != "false"),
        tempo: env("TEMPO_URL").unwrap_or_else(|| "http://localhost:3200".to_string()),
        loki: env("LOKI_URL").unwrap_or_else(|| "http://localhost:3100".to_string()),
        timeout: env("LEAKCHECK_TIMEOUT").and_then(|v| v.parse().ok()).unwrap_or(120),
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        match flag.as_str() {
            "--run-id" => a.run_id = value(),
            "--patients" => a.patients = value().parse().unwrap_or_else(|_| fail("--patients takes a number")),
            "--batches" => a.batches = value().parse().unwrap_or_else(|_| fail("--batches takes a number")),
            "--hostile" => a.hostile = true,
            "--tempo" => a.tempo = value(),
            "--loki" => a.loki = value(),
            "--timeout" => a.timeout = value().parse().unwrap_or_else(|_| fail("--timeout takes seconds")),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => fail(&format!("unknown flag {flag}\n\n{USAGE}")),
        }
    }
    a
}

/// A planted value, and what to call it in the report.
struct Needle {
    value: String,
    kind: Kind,
    trick: Option<&'static str>,
}

fn main() {
    let args = args();
    let run = args.run_id.to_lowercase();
    let run_bits = if run.len() == 8 { u32::from_str_radix(&run, 16).ok() } else { None };
    let Some(run_bits) = run_bits else { fail("the run id must be eight hex digits") };
    let tempo = Url::parse(&args.tempo).unwrap_or_else(|e| fail(&e));
    let loki = Url::parse(&args.loki).unwrap_or_else(|e| fail(&e));

    let mut needles = Vec::new();
    for batch in 0..args.batches {
        let mut patients: Vec<(Patient, Option<&'static str>)> = Vec::new();
        for i in 0..args.patients {
            patients.push((Patient::new(run_bits, batch, i), None));
        }
        if args.hostile {
            for (t, trick) in TRICKS.iter().enumerate() {
                patients.push((Patient::new(run_bits, batch, HOSTILE_BASE + t as u32), Some(*trick)));
            }
        }
        for (p, trick) in patients {
            for (kind, value) in p.identifiers() {
                // A hostile trick plants one value of its patient.
                let planted = match trick.map(synth::trick_plants) {
                    None => true,
                    Some(Kind::Name) => kind == Kind::Name || kind == Kind::Surname,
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
        let traces = fetch_traces(&tempo, &run);
        let logs = fetch_logs(&loki, &format!("{{service_instance_id=\"run-{run}\"}}"));
        let arrived = matches!((&traces, &logs), (Ok(t), Ok(l)) if !t.is_empty() && !l.is_empty());
        if arrived || Instant::now() >= deadline {
            break (traces, logs);
        }
        thread::sleep(Duration::from_secs(2));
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
        let e = by_kind.entry(n.kind).or_insert((0, 0));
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
        let mark = if search.kept.contains(keep) { "  kept     " } else { "  MISSING  " };
        println!("{mark}{keep}");
    }

    match fetch_logs(&loki, &format!("{{service_name=\"qedact\"}} | qedact_source_instance=\"run-{run}\"")) {
        Ok(streams) => {
            let mut by_entity: BTreeMap<String, u64> = BTreeMap::new();
            for s in &streams {
                let entity = s.get("labels").and_then(|l| l.get("qedact_entity")).and_then(|e| e.as_str()).unwrap_or("?").to_string();
                for line in s.get("body").and_then(|b| b.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
                    // "redacted <count> <ENTITY> in ...", or "found ..." in flag mode
                    let count = line
                        .as_array()
                        .and_then(|pair| pair.get(1))
                        .and_then(|b| b.as_str())
                        .and_then(|b| b.split_whitespace().nth(1))
                        .and_then(|c| c.parse::<u64>().ok())
                        .unwrap_or(1);
                    *by_entity.entry(entity.clone()).or_insert(0) += count;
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

    let (verdict, status) = if missing {
        ("FAIL: the run's data didn't arrive, so nothing was checked", 2)
    } else if !search.fields.is_empty() {
        ("FAIL: planted PHI reached the backend", 1)
    } else {
        ("PASS: data arrived and no planted PHI reached the backend", 0)
    };
    println!("\n{verdict}");
    std::process::exit(status);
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
    fn new(needles: &'a [Needle]) -> Search<'a> {
        Search { needles, leaked: BTreeSet::new(), fields: BTreeMap::new(), kept: BTreeSet::new() }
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
                            None => n.kind.label().to_string(),
                        };
                        *self.fields.entry((path.to_string(), what)).or_insert(0) += 1;
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.walk(item, path);
                }
            }
            Value::Object(fields) => {
                let named = match node.get("key") {
                    Some(Value::String(key)) => format!("{path}[{key}]"),
                    _ => path.to_string(),
                };
                for (name, value) in fields {
                    if name == "key" {
                        continue;
                    }
                    // OTLP JSON's wrappers say nothing about where a value came from.
                    let skip = matches!(name.as_str(), "value" | "stringValue" | "values" | "arrayValue" | "kvlistValue");
                    let next = if skip { named.clone() } else { format!("{named}.{name}") };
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
    let word = |c: Option<char>| c.map_or(false, |c| c.is_alphanumeric());
    for (at, _) in text.match_indices(needle) {
        if !word(text[..at].chars().next_back()) && !word(text[at + needle.len()..].chars().next()) {
            return true;
        }
    }
    false
}

/// Every trace of the run, as Tempo returns it.
fn fetch_traces(tempo: &Url, run: &str) -> Result<Vec<Value>, String> {
    let (start, end) = window();
    let query = format!("{{ resource.service.instance.id = \"run-{run}\" }}");
    let found = get_json(tempo, "/api/search", &[("q", &query), ("limit", "1000"), ("start", &start.to_string()), ("end", &end.to_string())])?;
    let mut docs = Vec::new();
    for t in found.get("traces").and_then(|t| t.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
        if let Some(id) = t.get("traceID").and_then(|i| i.as_str()) {
            docs.push(get_json(tempo, &format!("/api/traces/{id}"), &[])?);
        }
    }
    Ok(docs)
}

/// Every log stream a LogQL query selects, with its labels, structured metadata and lines.
fn fetch_logs(loki: &Url, query: &str) -> Result<Vec<Value>, String> {
    let (start, end) = window();
    let found = get_json(
        loki,
        "/loki/api/v1/query_range",
        &[("query", query), ("limit", "5000"), ("start", &format!("{start}000000000")), ("end", &format!("{end}000000000"))],
    )?;
    // A stream's labels hold indexed attributes and structured metadata, and its lines hold the
    // log bodies. Renamed so the report says which.
    let mut streams = Vec::new();
    let result = found.get("data").and_then(|d| d.get("result")).and_then(|r| r.as_array());
    for s in result.map(|a| a.as_slice()).unwrap_or(&[]) {
        let labels = s.get("stream").cloned().unwrap_or(Value::Null);
        let body = s.get("values").cloned().unwrap_or(Value::Null);
        streams.push(Value::Object(vec![("labels".to_string(), labels), ("body".to_string(), body)]));
    }
    Ok(streams)
}

/// The last hour, in seconds since the epoch, with a minute's slack for clock skew.
fn window() -> (u64, u64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    (now - 3600, now + 60)
}

/// `text` with everything but unreserved characters percent-encoded, for a query string.
fn encode(text: &str) -> String {
    let hex = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_' || b == b'~' {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex[(b / 16) as usize] as char);
            out.push(hex[(b % 16) as usize] as char);
        }
    }
    out
}

fn get_json(base: &Url, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let mut target = format!("{}{path}", base.path.trim_end_matches('/'));
    for (i, (k, v)) in query.iter().enumerate() {
        target.push(if i == 0 { '?' } else { '&' });
        target.push_str(&encode(k));
        target.push('=');
        target.push_str(&encode(v));
    }
    let client = Client::new(base, Duration::from_secs(30));
    let response = client.send("GET", &target, &Headers::new(), b"").map_err(|e| format!("GET {target}: {e}"))?;
    if response.status != 200 {
        return Err(format!("GET {target}: {} {}", response.status, String::from_utf8_lossy(&response.body).trim()));
    }
    let body = String::from_utf8(response.body).map_err(|_| format!("GET {target}: not text"))?;
    // Hostile input nests deeply, past the parser's default limit.
    json::parse_nested(&body, 100_000).map_err(|e| format!("GET {target}: not JSON at byte {}: {}", e.at, e.reason))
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
        if start > 0 {
            parts.push(&rest[..start]);
        }
        parts.push(&rest[start..end]);
        rest = &rest[end..];
    }
    parts.push(rest);

    let mut out = String::new();
    let mut i = 0;
    while i < parts.len() {
        let mut run = 1;
        while parts[i].starts_with('[') && i + run < parts.len() && parts[i + run] == parts[i] {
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
    use super::*;

    #[test]
    fn needles_match_whole_words() {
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

    #[test]
    fn encodes_queries() {
        assert_eq!(encode("{a=\"b c\"}"), "%7Ba%3D%22b%20c%22%7D");
    }
}
