use std::collections::{BTreeMap, BTreeSet};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cli::{environment, environment_number, environment_or, environment_switch, fail, Flags};
use http::{Client, Headers, Url};
use json::Value;
use leaks::{exit_with, print_text_that_must_arrive_intact, LeakTally, EXIT_FAILED, EXIT_LEAKED, EXIT_PASSED};
use synth::{HostileTrick, Kind, Patient, TEXT_THAT_MUST_ARRIVE_INTACT};

const USAGE: &str = "leakcheck --run-id HEX8 [--patients N] [--batches N] [--hostile] [--tempo URL] [--loki URL] [--timeout SECONDS]

Searches Tempo and Loki for the PHI a generator run planted. The environment can also set
RUN_ID, PATIENTS, HOSTILE, TEMPO_URL, LOKI_URL and LEAKCHECK_TIMEOUT.";

const JSON_NESTING_LIMIT_FOR_HOSTILE_RUNS: usize = 100_000;
const SEARCH_WINDOW_SECONDS: u64 = 3600;
const CLOCK_SKEW_SECONDS: u64 = 60;

struct Options {
    run_id: String,
    patients: u32,
    batches: u64,
    hostile: bool,
    tempo: String,
    loki: String,
    timeout_seconds: u64,
}

fn parse_options() -> Options {
    let mut options = Options {
        run_id: environment("RUN_ID").unwrap_or_default(),
        patients: environment_number("PATIENTS", 5),
        batches: 1,
        hostile: environment_switch("HOSTILE"),
        tempo: environment_or("TEMPO_URL", "http://localhost:3200"),
        loki: environment_or("LOKI_URL", "http://localhost:3100"),
        timeout_seconds: environment_number("LEAKCHECK_TIMEOUT", 120),
    };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--run-id" => options.run_id = flags.value(&flag),
            "--patients" => options.patients = flags.number(&flag),
            "--batches" => options.batches = flags.number(&flag),
            "--hostile" => options.hostile = true,
            "--tempo" => options.tempo = flags.value(&flag),
            "--loki" => options.loki = flags.value(&flag),
            "--timeout" => options.timeout_seconds = flags.number(&flag),
            _ => flags.unknown(&flag),
        }
    }
    options
}

struct PlantedValue {
    value: String,
    kind: Kind,
    trick: Option<HostileTrick>,
}

impl PlantedValue {
    fn description(&self) -> String {
        match self.trick {
            Some(trick) => format!("{}, hostile: {}", self.kind.label(), trick.name()),
            None => self.kind.label().to_string(),
        }
    }
}

fn planted_values(options: &Options, run_number: u32) -> Vec<PlantedValue> {
    let mut planted = Vec::new();
    for batch in 0..options.batches {
        let mut patients: Vec<(Patient, Option<HostileTrick>)> = synth::patients(run_number, batch, options.patients).map(|patient| (patient, None)).collect();
        if options.hostile {
            for trick in HostileTrick::ALL {
                patients.push((trick.patient(run_number, batch), Some(trick)));
            }
        }
        for (patient, trick) in patients {
            for (kind, value) in patient.planted_values() {
                if trick.is_none_or(|trick| trick.plants(kind)) {
                    planted.push(PlantedValue { value, kind, trick });
                }
            }
        }
    }
    planted
}

fn main() {
    let options = parse_options();
    let run = options.run_id.to_lowercase();
    let run_number = synth::parse_run_id(&run).unwrap_or_else(|error| fail(&error));
    let tempo = Url::parse(&options.tempo).unwrap_or_else(|error| fail(&error));
    let loki = Url::parse(&options.loki).unwrap_or_else(|error| fail(&error));
    let planted = planted_values(&options, run_number);
    let (traces, logs) = wait_for_traces_and_logs(&tempo, &loki, &run, Duration::from_secs(options.timeout_seconds));

    let mut search = Search::new(&planted);
    let mut nothing_arrived = false;
    for (signal, fetched) in [("traces", traces), ("logs", logs)] {
        match fetched {
            Ok(documents) if documents.is_empty() => {
                println!("{signal}: none arrived for run-{run}");
                nothing_arrived = true;
            }
            Ok(documents) => {
                for document in &documents {
                    search.walk(document, signal);
                }
                println!("{signal}: {} documents", documents.len());
            }
            Err(error) => {
                println!("{signal}: {error}");
                nothing_arrived = true;
            }
        }
    }

    report_leaks(&planted, &search);
    report_findings(&loki, &run);

    let (verdict, status) = if nothing_arrived {
        ("FAIL: the run's data didn't arrive, so nothing was checked", EXIT_FAILED)
    } else if !search.leaks_by_field.is_empty() {
        ("FAIL: planted PHI reached the backend", EXIT_LEAKED)
    } else {
        ("PASS: data arrived and no planted PHI reached the backend", EXIT_PASSED)
    };
    exit_with(verdict, status)
}

type Fetched = Result<Vec<Value>, String>;

fn wait_for_traces_and_logs(tempo: &Url, loki: &Url, run: &str, timeout: Duration) -> (Fetched, Fetched) {
    let deadline = Instant::now() + timeout;
    loop {
        let traces = fetch_traces(tempo, run);
        let logs = fetch_logs(loki, &format!("{{service_instance_id=\"run-{run}\"}}"));
        let arrived = matches!((&traces, &logs), (Ok(traces), Ok(logs)) if !traces.is_empty() && !logs.is_empty());
        if arrived || Instant::now() >= deadline {
            return (traces, logs);
        }
        thread::sleep(Duration::from_secs(2));
    }
}

fn report_leaks(planted: &[PlantedValue], search: &Search) {
    println!("\nPlanted values that reached the backend:");
    let mut tally = LeakTally::default();
    for (index, value) in planted.iter().enumerate() {
        tally.add(value.kind, search.leaked.contains(&index));
    }
    tally.print();

    if !search.leaks_by_field.is_empty() {
        println!("\nLEAKED through:");
        for ((field, description), count) in &search.leaks_by_field {
            println!("  {count:>4}  {}  ({description})", collapse_repeated_keys(field));
        }
    }

    print_text_that_must_arrive_intact(&TEXT_THAT_MUST_ARRIVE_INTACT, |text| search.intact.contains(text));
}

fn array_items(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn redacted_count_in_finding_line(line: &Value) -> u64 {
    line.as_array()
        .and_then(|timestamp_and_line| timestamp_and_line.get(1))
        .and_then(|text| text.as_str())
        .and_then(|text| text.split_whitespace().nth(1))
        .and_then(|count| count.parse::<u64>().ok())
        .unwrap_or(1)
}

fn report_findings(loki: &Url, run: &str) {
    match fetch_logs(loki, &format!("{{service_name=\"qedact\"}} | qedact_source_instance=\"run-{run}\"")) {
        Ok(streams) => {
            let mut count_by_entity: BTreeMap<String, u64> = BTreeMap::new();
            for stream in &streams {
                let entity = stream
                    .get("labels")
                    .and_then(|labels| labels.get("qedact_entity"))
                    .and_then(|entity| entity.as_str())
                    .unwrap_or("?")
                    .to_string();
                for line in array_items(stream.get("body")) {
                    *count_by_entity.entry(entity.clone()).or_insert(0) += redacted_count_in_finding_line(line);
                }
            }
            if count_by_entity.is_empty() {
                println!("\nqedact reported no findings for this run.");
            } else {
                println!("\nqedact's findings for this run, by entity:");
                for (entity, count) in &count_by_entity {
                    println!("  {count:>5}  {entity}");
                }
            }
        }
        Err(error) => println!("\nqedact's findings: {error}"),
    }
}

struct Search<'a> {
    planted: &'a [PlantedValue],
    leaked: BTreeSet<usize>,
    leaks_by_field: BTreeMap<(String, String), usize>,
    intact: BTreeSet<&'static str>,
}

fn is_otlp_json_wrapper(member: &str) -> bool {
    matches!(member, "value" | "stringValue" | "values" | "arrayValue" | "kvlistValue")
}

impl<'a> Search<'a> {
    fn new(planted: &'a [PlantedValue]) -> Search<'a> {
        Search { planted, leaked: BTreeSet::new(), leaks_by_field: BTreeMap::new(), intact: BTreeSet::new() }
    }

    fn walk(&mut self, node: &Value, path: &str) {
        match node {
            Value::String(text) => {
                for expected in TEXT_THAT_MUST_ARRIVE_INTACT {
                    if text.contains(expected) {
                        self.intact.insert(expected);
                    }
                }
                for (index, planted) in self.planted.iter().enumerate() {
                    if contains_whole_word(text, &planted.value) {
                        self.leaked.insert(index);
                        *self.leaks_by_field.entry((path.to_string(), planted.description())).or_insert(0) += 1;
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.walk(item, path);
                }
            }
            Value::Object(members) => {
                let field = match node.get("key") {
                    Some(Value::String(key)) => format!("{path}[{key}]"),
                    _ => path.to_string(),
                };
                for (name, value) in members {
                    if name == "key" {
                        continue;
                    }
                    let inner_path = if is_otlp_json_wrapper(name) { field.clone() } else { format!("{field}.{name}") };
                    self.walk(value, &inner_path);
                }
            }
            _ => {}
        }
    }
}

fn contains_whole_word(text: &str, word: &str) -> bool {
    let is_word_character = |character: Option<char>| character.is_some_and(char::is_alphanumeric);
    text.match_indices(word)
        .any(|(at, _)| !is_word_character(text[..at].chars().next_back()) && !is_word_character(text[at + word.len()..].chars().next()))
}

fn fetch_traces(tempo: &Url, run: &str) -> Fetched {
    let (start, end) = search_window();
    let query = format!("{{ resource.service.instance.id = \"run-{run}\" }}");
    let found = get_json(tempo, "/api/search", &[("q", &query), ("limit", "1000"), ("start", &start.to_string()), ("end", &end.to_string())])?;
    let mut documents = Vec::new();
    for trace in array_items(found.get("traces")) {
        if let Some(id) = trace.get("traceID").and_then(|id| id.as_str()) {
            documents.push(get_json(tempo, &format!("/api/traces/{id}"), &[])?);
        }
    }
    Ok(documents)
}

fn fetch_logs(loki: &Url, query: &str) -> Fetched {
    let (start, end) = search_window();
    let found = get_json(
        loki,
        "/loki/api/v1/query_range",
        &[("query", query), ("limit", "5000"), ("start", &format!("{start}000000000")), ("end", &format!("{end}000000000"))],
    )?;
    let mut streams = Vec::new();
    for stream in array_items(found.get("data").and_then(|data| data.get("result"))) {
        let labels = stream.get("stream").cloned().unwrap_or(Value::Null);
        let body = stream.get("values").cloned().unwrap_or(Value::Null);
        streams.push(Value::Object(vec![("labels".to_string(), labels), ("body".to_string(), body)]));
    }
    Ok(streams)
}

fn search_window() -> (u64, u64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
    (now - SEARCH_WINDOW_SECONDS, now + CLOCK_SKEW_SECONDS)
}

fn get_json(base: &Url, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let target = format!("{}{path}{}", base.path.trim_end_matches('/'), http::query_string(query));
    let client = Client::new(base, Duration::from_secs(30));
    let response = client.send("GET", &target, &Headers::new(), b"").map_err(|error| format!("GET {target}: {error}"))?;
    if response.status != 200 {
        return Err(format!("GET {target}: {} {}", response.status, String::from_utf8_lossy(&response.body).trim()));
    }
    let body = String::from_utf8(response.body).map_err(|_| format!("GET {target}: not text"))?;
    json::parse_nested(&body, JSON_NESTING_LIMIT_FOR_HOSTILE_RUNS).map_err(|error| format!("GET {target}: not JSON at byte {}: {}", error.at, error.reason))
}

fn split_into_keys_and_text(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = path;
    while let Some(start) = rest.find('[') {
        let Some(end) = rest[start..].find(']').map(|close| start + close + 1) else {
            break;
        };
        if start > 0 {
            parts.push(&rest[..start]);
        }
        parts.push(&rest[start..end]);
        rest = &rest[end..];
    }
    parts.push(rest);
    parts
}

fn collapse_repeated_keys(path: &str) -> String {
    let parts = split_into_keys_and_text(path);
    let mut collapsed = String::new();
    let mut index = 0;
    while index < parts.len() {
        let mut repeats = 1;
        while parts[index].starts_with('[') && index + repeats < parts.len() && parts[index + repeats] == parts[index] {
            repeats += 1;
        }
        collapsed.push_str(parts[index]);
        if repeats > 1 {
            collapsed.push_str(&format!("×{repeats}"));
        }
        index += repeats;
    }
    collapsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planted_values_match_only_as_whole_words() {
        assert!(contains_whole_word("zip 97024.", "97024"));
        assert!(!contains_whole_word("1797024301", "97024"));
        assert!(contains_whole_word("for Ada Okafor (MRN", "Ada Okafor"));
        assert!(!contains_whole_word("Okafors", "Okafor"));
    }

    #[test]
    fn collapses_runs_of_one_key() {
        assert_eq!(collapse_repeated_keys("a[x][mrn][mrn][mrn].b  (t)"), "a[x][mrn]×3.b  (t)");
        assert_eq!(collapse_repeated_keys("spans.name"), "spans.name");
        assert_eq!(collapse_repeated_keys("a[k][j][k]"), "a[k][j][k]");
    }

    #[test]
    fn reads_the_count_from_a_finding_line() {
        let line = json::parse(r#"["1766000000000000000", "redacted 3 PERSON in span name"]"#).unwrap();
        assert_eq!(redacted_count_in_finding_line(&line), 3);
    }
}
