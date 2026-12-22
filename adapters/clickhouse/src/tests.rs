use std::sync::{Arc, Mutex};
use std::time::Duration;

use findings::Mode;
use http::{Client, Limits, Request, Response, Url};
use service_testing::{serve, service, Serving, TIMEOUT};

use crate::{ClickHouseAdapter, Settings, TypedColumns};

const SSN: &str = "536-22-8814";
const EMAIL: &str = "ada.okafor@example.org";
const PASSWORD: &str = "upstream-password";
const POLICY: &str = "[detect.keys]\nentities = ['EMAIL_ADDRESS', 'US_SSN']\n";
const INSERT: &str = "INSERT INTO visits FORMAT JSONEachRow\n";
const DESCRIBED: &str = r#"{"name":"id","type":"UInt64"}
{"name":"note","type":"Nullable(String)"}
{"name":"born","type":"Date"}
{"name":"labels","type":"Map(String, String)"}
"#;

struct Proxy {
    serving: Serving,
    received: Arc<Mutex<Vec<Request>>>,
}

fn clickhouse(request: &Request) -> Response {
    let pairs = http::query_pairs(&request.target).unwrap();
    let query = pairs.iter().find(|(name, _)| name == "query").map(|(_, query)| query.as_str()).unwrap_or("");
    if query.starts_with("DESCRIBE TABLE `visits`") {
        return Response::text(200, DESCRIBED);
    }
    if query.contains("`missing`") {
        let mut response = Response::text(404, "Code: 60. DB::Exception: no such table");
        response.headers.add("X-ClickHouse-Exception-Code", "60");
        return response;
    }
    Response::text(200, if request.path() == "/ping" { "Ok.\n" } else { "" })
}

fn start(port: u16, mode: Mode, typed_columns: TypedColumns, kept_columns: &[&str]) -> Proxy {
    let received = Arc::new(Mutex::new(Vec::new()));
    let upstream = format!("127.0.0.1:{}", port + 40);
    {
        let (received, upstream) = (received.clone(), upstream.clone());
        std::thread::spawn(move || {
            let answer = |request: &Request| {
                received.lock().unwrap().push(Request { method: request.method.clone(), target: request.target.clone(), headers: request.headers.clone(), body: request.body.clone() });
                clickhouse(request)
            };
            http::serve(&upstream, 4, Limits { max_head: 65536, max_body: 65536 }, Duration::from_secs(10), answer)
        });
    }
    let settings = Settings {
        listen: format!("127.0.0.1:{port}"),
        upstream: Client::new(&Url::parse(&format!("http://{upstream}")).unwrap(), TIMEOUT),
        typed_columns,
        kept_columns: kept_columns.iter().map(|column| column.to_string()).collect(),
        key: vec![7; 16],
        threads: 2,
        max_body: 4096,
    };
    Proxy { serving: serve(ClickHouseAdapter::open(settings, None), service(&format!("clickhouse-{port}"), POLICY, mode), port), received }
}

impl Proxy {
    fn post(&self, target: &str, body: &str) -> (u16, String) {
        self.serving.send("POST", target, &[("X-ClickHouse-User", "writer"), ("X-ClickHouse-Key", PASSWORD), ("X-App", "intake")], body.as_bytes())
    }

    fn inserted(&self) -> Vec<(String, String)> {
        let received = std::mem::take(&mut *self.received.lock().unwrap());
        let inserts = received.into_iter().filter(|request| request.target.contains("INSERT"));
        inserts.map(|request| (request.target, String::from_utf8(request.body).unwrap())).collect()
    }
}

#[test]
fn forwards_an_insert_redacted_with_its_settings_and_credentials() {
    let proxy = start(19411, Mode::Redact, TypedColumns::Refuse, &[]);
    let row = format!("{{\"id\": 7, \"note\": \"mail {EMAIL}\", \"labels\": {{\"{EMAIL}\": \"x\"}}}}");
    let (status, answer) = proxy.post("/?async_insert=1&user=writer", &format!("/* rows */ insert into visits settings wait_for_async_insert=1 format NDJSON {row}"));
    assert_eq!((status, answer.as_str()), (200, ""));
    let credentials = proxy.received.lock().unwrap().iter().filter(|request| request.headers.get("X-ClickHouse-Key") == Some(PASSWORD)).count();
    assert_eq!(credentials, 2);
    let inserted = proxy.inserted();
    assert_eq!(inserted.len(), 1);
    let (target, body) = &inserted[0];
    assert!(target.starts_with("/?query=INSERT%20INTO%20%60visits%60%20FORMAT%20JSONEachRow&async_insert=1&user=writer&wait_for_async_insert=1&insert_deduplication_token="), "{target}");
    assert_eq!(body, "{\"id\":7,\"note\":\"mail <EMAIL_ADDRESS>\",\"labels\":{\"<EMAIL_ADDRESS>\":\"x\"}}\n");
    assert!(proxy.serving.telemetry.is_only_findings() && proxy.serving.telemetry.holds("visits.note"));
    assert!(!proxy.serving.telemetry.holds(EMAIL) && !proxy.serving.telemetry.holds(PASSWORD));
    assert!(proxy.serving.metrics().contains("qedact_clickhouse_requests_total"));
}

#[test]
fn rows_that_differ_only_in_what_was_redacted_get_different_deduplication_tokens() {
    let proxy = start(19412, Mode::Redact, TypedColumns::Refuse, &[]);
    for email in [EMAIL, "sam.lee@example.org", EMAIL] {
        assert_eq!(proxy.post("/", &format!("{INSERT}{{\"note\":\"{email}\"}}")).0, 200);
    }
    proxy.post("/?insert_deduplication_token=batch-7", &format!("{INSERT}{{\"note\":\"{EMAIL}\"}}"));
    proxy.post("/", &format!("{INSERT}{{\"note\":\"nothing\"}}"));
    let inserted = proxy.inserted();
    assert!(inserted[0].1 == inserted[1].1 && inserted[0].0 != inserted[1].0 && inserted[0] == inserted[2]);
    assert!(inserted[3].0.ends_with("&insert_deduplication_token=batch-7"));
    assert!(!inserted[4].0.contains("insert_deduplication_token"));
}

#[test]
fn a_value_in_a_typed_column_is_refused_nulled_or_kept_as_configured() {
    let row = format!("{INSERT}{{\"id\":7,\"note\":\"{EMAIL}\",\"born\":\"{SSN}\"}}");
    let refusing = start(19413, Mode::Redact, TypedColumns::Refuse, &[]);
    let (status, answer) = refusing.post("/", &row);
    assert!(status == 400 && answer.contains("row 1 has US_SSN in column born, whose type, Date,") && !answer.contains(SSN), "{answer}");
    assert!(refusing.inserted().is_empty() && refusing.serving.telemetry.holds("blocked"));
    let nulling = start(19414, Mode::Redact, TypedColumns::Null, &[]);
    assert_eq!(nulling.post("/", &row).0, 200);
    assert_eq!(nulling.inserted()[0].1, "{\"id\":7,\"note\":\"<EMAIL_ADDRESS>\",\"born\":null}\n");
    let keeping = start(19415, Mode::Redact, TypedColumns::Refuse, &["visits.born", "note"]);
    assert_eq!(keeping.post("/", &row).0, 200);
    assert_eq!(keeping.inserted()[0].1, format!("{{\"id\":7,\"note\":\"<EMAIL_ADDRESS>\",\"born\":\"{SSN}\"}}\n"));
    assert!(keeping.serving.telemetry.holds("flagged") && !keeping.serving.telemetry.holds(SSN));
}

#[test]
fn nothing_it_cannot_read_reaches_clickhouse_or_is_repeated() {
    let proxy = start(19416, Mode::Redact, TypedColumns::Refuse, &[]);
    let row = format!("{{\"note\":\"{SSN}\"}}");
    for (target, body) in [
        ("/", format!("INSERT INTO visits VALUES ('{SSN}')")),
        ("/", format!("SELECT '{SSN}'")),
        ("/", format!("{INSERT}{row}; SELECT 1")),
        ("/", format!("{INSERT}{row} {SSN}")),
        ("/", format!("INSERT INTO visits FORMAT CSV\n{SSN}")),
        ("/?input_format=CSV", format!("{INSERT}{row}")),
        ("/?query=INSERT%20INTO%20visits%20FORMAT%20Native", row.clone()),
        ("/?insert_deduplication_token=536-22-8814", format!("{INSERT}{{}}")),
        ("/", format!("{INSERT}{{\"{SSN}\":1}}")),
        ("/", format!("INSERT INTO `{SSN}` FORMAT JSONEachRow {{}}")),
        ("/upload", format!("{INSERT}{row}")),
    ] {
        let (status, answer) = proxy.post(target, &body);
        assert!(matches!(status, 400 | 404) && answer.starts_with("qedact: ") && !answer.contains(SSN), "{status} {answer}");
    }
    assert_eq!(proxy.serving.send("POST", "/", &[("Content-Encoding", "zstd")], INSERT.as_bytes()).0, 415);
    assert_eq!(proxy.serving.send("GET", "/?query=SELECT%201", &[], b"").0, 400);
    assert!(proxy.inserted().is_empty());
}

#[test]
fn passes_back_clickhouse_errors_and_reads_gzip() {
    let proxy = start(19417, Mode::Redact, TypedColumns::Refuse, &[]);
    for row in ["{}".to_string(), format!("{{\"note\":\"{SSN}\"}}")] {
        let (status, answer) = proxy.post("/?query=INSERT%20INTO%20missing%20FORMAT%20JSONLines", &row);
        assert_eq!((status, answer.as_str()), (404, "Code: 60. DB::Exception: no such table"));
    }
    let zipped = gzip::compress(format!("{INSERT}{{\"note\":\"{SSN}\"}}").as_bytes(), 6);
    assert_eq!(proxy.serving.send("POST", "/", &[("Content-Encoding", "gzip")], &zipped).0, 200);
    assert_eq!(proxy.inserted().last().unwrap().1, "{\"note\":\"<US_SSN>\"}\n");
    assert_eq!(proxy.serving.send("GET", "/ping", &[], b""), (200, "Ok.\n".to_string()));
    proxy.serving.service.lifecycle.start_draining();
    assert_eq!(proxy.post("/", INSERT).0, 503);
}

#[test]
fn flag_mode_forwards_the_rows_as_they_came() {
    let proxy = start(19418, Mode::Flag, TypedColumns::Refuse, &[]);
    assert_eq!(proxy.post("/", &format!("{INSERT}{{\"born\":\"{SSN}\"}}")).0, 200);
    assert_eq!(proxy.inserted()[0].1, format!("{{\"born\":\"{SSN}\"}}\n"));
    assert!(proxy.serving.telemetry.holds("flagged") && !proxy.serving.telemetry.holds(SSN));
}
