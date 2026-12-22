use std::time::Duration;

use cli::{environment, environment_number, fail, Flags};
use http::{Client, Headers, Url};
use leaks::{collect_strings, quoted, random_run_id, Survivors};
use synth::Patient;

const USAGE: &str = "clickhousecheck [--run-id HEX8] [--patients N] [--proxy URL] [--clickhouse URL]

Makes a table in ClickHouse, inserts rows carrying planted PHI into it through qedact, then reads the
table and the server's query log from ClickHouse itself. It fails if any planted value is in them, if
a row is missing, or if text that isn't PHI changed. The table is dropped at the end.
The environment can also set RUN_ID, PATIENTS, PROXY_URL, CLICKHOUSE_URL, and CLICKHOUSE_USER and
CLICKHOUSE_PASSWORD, which the table is made and read with.

Exit status: 0 nothing leaked, 1 planted PHI was stored, 2 a request failed or a row is missing.";

const EXIT_PASSED: i32 = 0;
const EXIT_LEAKED: i32 = 1;
const EXIT_FAILED: i32 = 2;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const TEXT_THAT_MUST_ARRIVE_INTACT: &str = "eligibility checked twice";
const COLUMNS: &str = "id UInt64, note String, patient Nullable(String), kind LowCardinality(String), born Nullable(Date), tags Array(String), \
     extra Map(String, String), `visits.note` Array(String), `visits.took` Array(UInt32), raw JSON, contact Tuple(name String, age UInt8)";

struct Options {
    run_id: String,
    patients: u32,
    proxy: String,
    clickhouse: String,
}

fn parse_options() -> Options {
    let mut options = Options {
        run_id: environment("RUN_ID").unwrap_or_else(random_run_id),
        patients: environment_number("PATIENTS", 8),
        proxy: environment("PROXY_URL").unwrap_or_else(|| "http://localhost:8124".to_string()),
        clickhouse: environment("CLICKHOUSE_URL").unwrap_or_else(|| "http://localhost:8123".to_string()),
    };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--run-id" => options.run_id = flags.value(&flag),
            "--patients" => options.patients = flags.number(&flag),
            "--proxy" => options.proxy = flags.value(&flag),
            "--clickhouse" => options.clickhouse = flags.value(&flag),
            _ => flags.unknown(&flag),
        }
    }
    options
}

struct Server {
    client: Client,
}

impl Server {
    fn at(url: &str) -> Server {
        let parsed = Url::parse(url).unwrap_or_else(|error| fail(&format!("{url}: {error}")));
        Server { client: Client::new(&parsed, REQUEST_TIMEOUT) }
    }

    fn ask(&self, settings: &[(&str, &str)], body: &[u8], is_gzip: bool) -> Result<String, String> {
        let mut headers = Headers::new();
        headers.add("X-App", "clickhousecheck");
        for (header, variable) in [("X-ClickHouse-User", "CLICKHOUSE_USER"), ("X-ClickHouse-Key", "CLICKHOUSE_PASSWORD")] {
            if let Some(value) = environment(variable) {
                headers.add(header, &value);
            }
        }
        if is_gzip {
            headers.add("Content-Encoding", "gzip");
        }
        let response = self.client.send("POST", &format!("/{}", http::query_string(settings)), &headers, body).map_err(|error| error.to_string())?;
        let answer = String::from_utf8_lossy(&response.body).into_owned();
        if response.status == 200 {
            Ok(answer)
        } else {
            Err(format!("status {}: {}", response.status, answer.chars().take(300).collect::<String>()))
        }
    }
}

struct Insert {
    settings: Vec<(&'static str, String)>,
    body: String,
    rows: usize,
}

fn rows_of(patient: &Patient) -> Vec<String> {
    let name = patient.full_name();
    let letter = format!(
        "{TEXT_THAT_MUST_ARRIVE_INTACT}\nCall {name}, born {}, MRN {}, at {} or {}.",
        patient.birth_date_iso(),
        patient.medical_record_number,
        patient.phone,
        patient.email
    );
    let address = format!("{}, {}", patient.street, patient.city_state_zip);
    let log = format!("ERROR lookup failed for {name} ssn={} from {} zip={}", patient.social_security_number, patient.documentation_ip, patient.zip);
    let nested = format!("{{\"name\":{},\"dob\":{},\"member_id\":{}}}", quoted(&name), quoted(&patient.birth_date_us()), quoted(&patient.member_id));
    vec![
        format!("{{\"id\":1,\"note\":{},\"patient\":{},\"kind\":\"letter\",\"extra\":{{\"address\":{},{}:\"email\"}}}}", quoted(&letter), quoted(&name), quoted(&address), quoted(&patient.email)),
        format!("{{\"id\":2,\"note\":{},\"kind\":\"log\",\"visits.note\":[{}],\"visits.took\":[31]}}", quoted(&log), quoted(&letter)),
        format!("{{\"id\":3,\"note\":{},\"tags\":[{},\"callback\"],\"raw\":{nested},\"contact\":{{\"name\":{},\"age\":41}}}}", quoted(&nested), quoted(&patient.phone), quoted(&name)),
        format!("{{\"id\":4,\"note\":{},\"patient\":null}}", quoted(&format!("{}, member {}, {}", patient.street, patient.member_id, patient.birth_date_long()))),
    ]
}

fn inserts(table: &str, patient: &Patient) -> Vec<Insert> {
    let rows = rows_of(patient);
    let query = format!("INSERT INTO {table} FORMAT JSONEachRow");
    let count = rows.len();
    vec![
        Insert { settings: vec![("query", query.clone())], body: rows.join("\n"), rows: count },
        Insert { settings: vec![("async_insert", "1".to_string()), ("wait_for_async_insert", "1".to_string())], body: format!("/* a note */ {query} {}", rows.join(" ")), rows: count },
        Insert { settings: vec![("async_insert", "0".to_string())], body: format!("INSERT INTO TABLE {table} FORMAT NDJSON [{}]", rows.join(",")), rows: count },
    ]
}

fn stored_strings(clickhouse: &Server, table: &str) -> Result<(usize, Vec<String>), String> {
    let mut strings = Vec::new();
    let stored = clickhouse.ask(&[], format!("SELECT * FROM {table} FORMAT JSONEachRow").as_bytes(), false)?;
    for line in stored.lines() {
        collect_strings(&json::parse(line).map_err(|_| "a stored row isn't JSON".to_string())?, &mut strings);
    }
    clickhouse.ask(&[], b"SYSTEM FLUSH LOGS", false)?;
    let logged = clickhouse.ask(&[], format!("SELECT query, exception FROM system.query_log WHERE query LIKE '%{table}%' FORMAT JSONEachRow").as_bytes(), false)?;
    let rows = stored.lines().count();
    for line in logged.lines() {
        collect_strings(&json::parse(line).map_err(|_| "a logged query isn't JSON".to_string())?, &mut strings);
    }
    Ok((rows, strings))
}

fn main() {
    let options = parse_options();
    let run = options.run_id.to_lowercase();
    let Some(run_number) = synth::parse_run_id(&run) else { fail("the run id must be eight hex digits") };
    let (proxy, clickhouse) = (Server::at(&options.proxy), Server::at(&options.clickhouse));
    let table = format!("clickhousecheck_{run}");
    if let Err(error) = clickhouse.ask(&[], format!("CREATE TABLE {table} ({COLUMNS}) ENGINE = MergeTree ORDER BY id").as_bytes(), false) {
        println!("FAIL: the table couldn't be made: {error}");
        std::process::exit(EXIT_FAILED);
    }
    let patients: Vec<Patient> = (0..options.patients).map(|index| Patient::new(run_number, 0, index)).collect();
    let mut failures = Vec::new();
    let mut sent = 0;
    for (index, patient) in patients.iter().enumerate() {
        for insert in inserts(&table, patient) {
            sent += insert.rows;
            let settings: Vec<(&str, &str)> = insert.settings.iter().map(|(name, value)| (*name, value.as_str())).collect();
            let is_gzip = index % 2 == 1;
            let body = if is_gzip { gzip::compress(insert.body.as_bytes(), 6) } else { insert.body.into_bytes() };
            if let Err(error) = proxy.ask(&settings, &body, is_gzip) {
                failures.push(format!("patient {index}: {error}"));
            }
        }
    }
    let read = stored_strings(&clickhouse, &table);
    if let Err(error) = clickhouse.ask(&[], format!("DROP TABLE {table}").as_bytes(), false) {
        println!("the table {table} couldn't be dropped: {error}");
    }
    let (stored, strings) = read.unwrap_or_else(|error| {
        println!("FAIL: the rows couldn't be read back: {error}");
        std::process::exit(EXIT_FAILED)
    });
    let survivors = Survivors::count(&patients, &strings);
    println!("clickhousecheck run {run}: {sent} rows sent through {}, {stored} stored at {}", options.proxy, options.clickhouse);
    println!("\nPlanted values in the stored rows or the query log:");
    survivors.print();
    let intact = strings.iter().filter(|text| text.contains(TEXT_THAT_MUST_ARRIVE_INTACT)).count();
    println!("\nText that isn't PHI: {intact} copies arrived intact");
    failures.iter().take(5).for_each(|failure| println!("  INSERT failed: {failure}"));
    let (verdict, status) = if !failures.is_empty() || sent == 0 || stored != sent {
        ("FAIL: INSERTs failed or rows are missing", EXIT_FAILED)
    } else if survivors.any() {
        ("FAIL: planted PHI was stored in ClickHouse", EXIT_LEAKED)
    } else if intact == 0 {
        ("FAIL: text that isn't PHI is missing", EXIT_FAILED)
    } else {
        ("PASS: no planted PHI was stored, and every row arrived", EXIT_PASSED)
    };
    println!("\n{verdict}");
    std::process::exit(status);
}

#[cfg(test)]
mod tests {
    use leaks::contains_value;

    use super::*;

    #[test]
    fn the_rows_are_json_and_plant_every_kind() {
        let patient = Patient::new(7, 0, 1);
        let mut strings = Vec::new();
        for row in rows_of(&patient) {
            collect_strings(&json::parse(&row).unwrap(), &mut strings);
        }
        for (kind, value) in patient.planted_values() {
            assert!(strings.iter().any(|text| contains_value(text, &value)), "{} {value} isn't planted", kind.label());
        }
    }
}
