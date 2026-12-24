use std::time::Instant;

use findings::Action;
use http::{Headers, Request, Response};
use service::incoming::{calling_app, Refusal};
use service::{Service, TelemetrySink};
use telemetry::log::{self, Field};

use crate::columns::Columns;
use crate::configuration::Settings;
use crate::insert::{refused, Insert};
use crate::metrics::{CLICKHOUSE_OVERHEAD, CLICKHOUSE_REQUESTS, CLICKHOUSE_ROWS};
use crate::redaction::{self, inspect, needs_columns, report};
use crate::statement::NOT_AN_INSERT;

pub const SIGNAL: &str = "clickhouse";
const MAX_ANSWER: usize = 16 << 20;
const PING: &str = "/ping";
const PASSED_BACK_PREFIX: &[u8] = b"x-clickhouse-";
const PASSED_BACK: [&str; 3] = ["content-type", "retry-after", "www-authenticate"];
const NOT_SERVED: &str = "qedact serves only POST / with an INSERT, and GET /ping";
const MAY_HAVE_BEEN_APPLIED: &str = "the connection to ClickHouse broke before it answered, so the INSERT may or may not have been applied";

enum Failure {
    Refused(Refusal),
    Answered(Response),
}

fn plain(status: u16, reason: &str) -> Response {
    let mut response = Response::text(status, &format!("qedact: {reason}\n"));
    if status == 503 {
        response.headers.add("Connection", "close");
    }
    response
}

fn is_passed_back(name: &str) -> bool {
    let is_of_clickhouse = name.as_bytes().get(..PASSED_BACK_PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PASSED_BACK_PREFIX));
    is_of_clickhouse || PASSED_BACK.iter().any(|passed| name.eq_ignore_ascii_case(passed))
}

fn ask(settings: &Settings, method: &str, target: &str, headers: &Headers, body: &str) -> Result<Response, Refusal> {
    let broken = |_| Refusal::new(502, "upstream_broken", MAY_HAVE_BEEN_APPLIED);
    let mut upstream = settings.upstream.open(method, target, headers, body.as_bytes()).map_err(broken)?;
    let mut response = Response { status: upstream.status, headers: Headers::new(), body: Vec::new() };
    for (name, value) in upstream.headers.0.iter().filter(|(name, _)| is_passed_back(name)) {
        response.headers.add(name, value);
    }
    response.body = upstream.body.read_to_end(MAX_ANSWER).map_err(broken)?;
    Ok(response)
}

fn columns(settings: &Settings, insert: &Insert) -> Result<Columns, Failure> {
    let answer = ask(settings, "POST", &insert.lookup_target(), &insert.headers, "")
        .map_err(|refusal| Failure::Refused(Refusal { reason: "ClickHouse couldn't be asked for the table's columns, so nothing was inserted".to_string(), ..refusal }))?;
    if answer.status != 200 {
        return Err(Failure::Answered(answer));
    }
    let described = String::from_utf8(answer.body).ok().and_then(|described| Columns::parse(&described));
    described.ok_or_else(|| {
        Failure::Refused(Refusal::new(502, "upstream_broken", "ClickHouse's description of the table can't be read, so nothing was inserted"))
    })
}

fn insert(settings: &Settings, service: &Service, sink: &dyn TelemetrySink, request: &Request, app: &str) -> Result<Response, Failure> {
    let started = Instant::now();
    let (insert, rows) = Insert::read(settings, request).map_err(Failure::Refused)?;
    let inspected = inspect(service, app, &insert, rows).map_err(Failure::Refused)?;
    let outgoing = if service.mode.redacts() {
        let columns = if needs_columns(&inspected) { Some(columns(settings, &insert)?) } else { None };
        redaction::redact(settings, &insert, &inspected, columns.as_ref()).map_err(|refusal| {
            report(service, sink, app, &insert, &inspected, &|_, _| Action::Blocked);
            Failure::Refused(refusal)
        })?
    } else {
        redaction::unchanged(&insert, &inspected)
    };
    let token = if outgoing.is_changed { insert.token_for_redacted_rows(&settings.key, redaction::rows_of(&insert, &inspected)) } else { None };
    report(service, sink, app, &insert, &inspected, &|row, position| outgoing.actions[row][position]);
    service.metrics.record_duration(&CLICKHOUSE_OVERHEAD, &[], started.elapsed());
    let response = ask(settings, "POST", &insert.target(token.as_deref()), &insert.headers, &outgoing.body).map_err(Failure::Refused)?;
    if response.status == 200 {
        service.metrics.add(&CLICKHOUSE_ROWS, &[("app", app)], insert.row_count as f64);
    }
    log::info(
        "clickhouse insert",
        &[
            ("app", Field::Text(app)),
            ("rows", Field::Number(insert.row_count as u64)),
            ("analyzed", Field::Number(inspected.stats.analyzed as u64)),
            ("detect_ms", Field::Number(inspected.stats.elapsed.as_millis() as u64)),
            ("found", Field::Number(inspected.values_found() as u64)),
            ("status", Field::Number(response.status as u64)),
        ],
    );
    Ok(response)
}

fn outcome_of(response: &Response) -> &'static str {
    match response.status {
        200 => "forwarded",
        400..=499 => "clickhouse_4xx",
        _ => "clickhouse_5xx",
    }
}

pub fn answer(settings: &Settings, service: &Service, sink: &dyn TelemetrySink, request: &Request) -> Response {
    let path = request.path();
    if request.method == "GET" && path == PING {
        return ask(settings, "GET", PING, &Headers::new(), "").unwrap_or_else(|_| plain(502, "ClickHouse didn't answer"));
    }
    if request.method == "GET" {
        if let Some(health) = service.answer_health(path) {
            return health;
        }
    }
    let app = calling_app(&request.headers);
    let count = |outcome: &str| service.metrics.add(&CLICKHOUSE_REQUESTS, &[("outcome", outcome), ("app", &app)], 1.0);
    if service.lifecycle.is_draining() {
        count("draining");
        return plain(503, "it is shutting down; nothing was inserted");
    }
    let _in_flight = service.lifecycle.track_request();
    let answered = match (request.method.as_str(), path) {
        ("POST", "/") => insert(settings, service, sink, request, &app),
        ("GET", "/") => Err(Failure::Refused(refused(NOT_AN_INSERT))),
        _ => Err(Failure::Refused(Refusal { status: 404, ..refused(NOT_SERVED) })),
    };
    match answered {
        Ok(response) | Err(Failure::Answered(response)) => {
            count(outcome_of(&response));
            response
        }
        Err(Failure::Refused(refusal)) => {
            count(refusal.outcome);
            plain(refusal.status, &refusal.reason)
        }
    }
}
