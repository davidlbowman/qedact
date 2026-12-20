//! Searches Tempo and Loki for a generator run's PHI canaries.
//!
//! It finds the run by `service.instance.id = run-<run id>`, fetches every trace and log line,
//! and walks the JSON for strings that hold `phi-<run id>` or one of the run's documentation
//! addresses. It reports each field a canary came through.
//!
//! Exit status: 0 if the run's data arrived and nothing leaked, 1 if something leaked, and 2 if
//! the data never arrived, since an empty backend would otherwise pass.

use std::collections::BTreeMap;
use std::net::Ipv6Addr;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::Parser;
use serde_json::Value;

#[derive(Parser)]
#[command(about = "Search Tempo and Loki for a generator run's PHI canaries")]
struct Args {
    /// The run id that the generator printed.
    #[arg(long, env = "RUN_ID")]
    run_id: String,
    /// Patients per batch in the run, for the canary addresses.
    #[arg(long, default_value_t = 5)]
    patients: u32,
    #[arg(long, env = "TEMPO_URL", default_value = "http://localhost:3200")]
    tempo: String,
    #[arg(long, env = "LOKI_URL", default_value = "http://localhost:3100")]
    loki: String,
    /// Seconds to wait for the run's traces and logs to show up.
    #[arg(long, env = "LEAKCHECK_TIMEOUT", default_value_t = 120)]
    timeout: u64,
}

fn main() {
    let args = Args::parse();
    let run = args.run_id.to_lowercase();
    let run_bits = u32::from_str_radix(&run, 16).unwrap_or_else(|_| {
        eprintln!("run id must be eight hex digits");
        std::process::exit(2)
    });
    let mut needles = vec![format!("phi-{run}")];
    // The same addresses the generator sends as client.address.
    needles.extend((0..args.patients).map(|i| {
        Ipv6Addr::new(
            0x2001,
            0x0db8,
            0xc0de,
            (run_bits >> 16) as u16,
            run_bits as u16,
            0,
            0,
            i as u16 + 1,
        )
        .to_string()
    }));

    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    let (traces, logs) = loop {
        let traces = fetch_traces(&args.tempo, &run);
        let logs = fetch_logs(&args.loki, &run);
        match (&traces, &logs) {
            (Ok(t), Ok(l)) if !t.is_empty() && !l.is_empty() => break (traces, logs),
            _ if Instant::now() >= deadline => break (traces, logs),
            _ => thread::sleep(Duration::from_secs(2)),
        }
    };

    let mut leaks: BTreeMap<String, usize> = BTreeMap::new();
    let mut missing = false;
    for (signal, fetched) in [("traces", traces), ("logs", logs)] {
        match fetched {
            Ok(docs) if docs.is_empty() => {
                println!("{signal}: none arrived for run-{run}");
                missing = true;
            }
            Ok(docs) => {
                let before: usize = leaks.values().sum();
                for doc in &docs {
                    walk(doc, signal, &needles, &mut leaks);
                }
                let found = leaks.values().sum::<usize>() - before;
                println!("{signal}: {} documents, {found} canaries found", docs.len());
            }
            Err(e) => {
                println!("{signal}: {e}");
                missing = true;
            }
        }
    }

    if !leaks.is_empty() {
        println!("\nLEAKED through:");
        for (field, count) in &leaks {
            println!("  {count:>4}  {}", collapse(field));
        }
    }
    let verdict = match (leaks.is_empty(), missing) {
        (_, true) => (
            "FAIL: the run's data didn't arrive, so nothing was checked",
            2,
        ),
        (false, false) => ("FAIL: PHI canaries reached the backend", 1),
        (true, false) => ("PASS: data arrived and no canary reached the backend", 0),
    };
    println!("\n{}", verdict.0);
    std::process::exit(verdict.1);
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

/// Every log stream of the run, with its labels, structured metadata and lines.
fn fetch_logs(loki: &str, run: &str) -> Result<Vec<Value>, String> {
    let (start, end) = window();
    let query = format!("{{service_instance_id=\"run-{run}\"}}");
    let found = get_json(
        &format!("{loki}/loki/api/v1/query_range"),
        &[
            ("query", &query),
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

/// The tricks of the generator's `--hostile`.
const TRICKS: [&str; 5] = ["unknown", "dup-value", "dup-key", "nested", "in-value"];

/// Records each string under `node` that holds a needle, by the field it was found in. An
/// object with a string `key`, like an OTLP attribute, names the field by that key.
fn walk(node: &Value, path: &str, needles: &[String], leaks: &mut BTreeMap<String, usize>) {
    match node {
        Value::String(text) => {
            if needles.iter().any(|n| text.contains(n.as_str())) {
                // The generator's hostile canaries end in the trick's name.
                let trick = TRICKS.iter().find(|t| text.contains(&format!("-{t}")));
                let at = match trick {
                    Some(t) => format!("{path}  (hostile: {t})"),
                    None => path.to_owned(),
                };
                *leaks.entry(at).or_default() += 1;
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, path, needles, leaks);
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
                walk(value, &next, needles, leaks);
            }
        }
        _ => {}
    }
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
    fn collapses_runs_of_one_key() {
        assert_eq!(collapse("a[x][mrn][mrn][mrn].b  (t)"), "a[x][mrn]×3.b  (t)");
        assert_eq!(collapse("spans.name"), "spans.name");
        assert_eq!(collapse("a[k][j][k]"), "a[k][j][k]");
    }
}
