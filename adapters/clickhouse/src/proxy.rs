use std::time::Instant;

use findings::Action;
use http::{Headers, Request, Response};
use service::incoming::{named_app, printable_name};
use service::{Service, TelemetrySink};
use telemetry::log::{self, Field};

use crate::columns::Columns;
use crate::configuration::Settings;
use crate::insert::{invalid, Insert, Refusal};
use crate::metrics::{CLICKHOUSE_OVERHEAD, CLICKHOUSE_REQUESTS, CLICKHOUSE_ROWS};
use crate::redaction::{self, inspect, needs_columns, report};
use crate::statement::NOT_AN_INSERT;

pub const SIGNAL: &str = "clickhouse";
const APP_HEADER: &str = "X-App";
const MAX_ANSWER: usize = 16 << 20;
const PING: &str = "/ping";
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
    let name = name.to_ascii_lowercase();
    name.starts_with("x-clickhouse-") || matches!(name.as_str(), "content-type" | "retry-after" | "www-authenticate")
}

fn ask(settings: &Settings, method: &str, target: &str, headers: &Headers, body: &str) -> Result<Response, Refusal> {
    let broken = |_| Refusal { status: 502, outcome: "upstream_broken", reason: MAY_HAVE_BEEN_APPLIED.to_string() };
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
        let reason = "ClickHouse's description of the table can't be read, so nothing was inserted".to_string();
        Failure::Refused(Refusal { status: 502, outcome: "upstream_broken", reason })
    })
}

fn insert(settings: &Settings, service: &Service, sink: &dyn TelemetrySink, request: &Request, app: &str) -> Result<Response, Failure> {
    let started = Instant::now();
    let insert = Insert::read(settings, request).map_err(Failure::Refused)?;
    let inspected = inspect(service, app, &insert).map_err(Failure::Refused)?;
    let outgoing = if service.mode.redacts() {
        let columns = if needs_columns(&inspected) { Some(columns(settings, &insert)?) } else { None };
        redaction::redact(settings, &insert, &inspected, columns.as_ref()).map_err(|refusal| {
            report(service, sink, app, &insert, &inspected, &|_, _| Action::Blocked);
            Failure::Refused(refusal)
        })?
    } else {
        redaction::unchanged(&insert, &inspected)
    };
    let token = if outgoing.is_changed { insert.token_for_redacted_rows(&settings.key) } else { None };
    report(service, sink, app, &insert, &inspected, &|row, position| outgoing.actions[row][position]);
    service.metrics.record_duration(&CLICKHOUSE_OVERHEAD, &[], started.elapsed());
    let response = ask(settings, "POST", &insert.target(token.as_deref()), &insert.headers, &outgoing.body).map_err(Failure::Refused)?;
    if response.status == 200 {
        service.metrics.add(&CLICKHOUSE_ROWS, &[("app", app)], insert.rows.len() as f64);
    }
    log::info(
        "clickhouse insert",
        &[
            ("app", Field::Text(app)),
            ("rows", Field::Number(insert.rows.len() as u64)),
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
    let app = named_app(request.headers.get(APP_HEADER).map(printable_name).into_iter());
    let count = |outcome: &str| service.metrics.add(&CLICKHOUSE_REQUESTS, &[("outcome", outcome), ("app", &app)], 1.0);
    if service.lifecycle.is_draining() {
        count("draining");
        return plain(503, "it is shutting down; nothing was inserted");
    }
    let _in_flight = service.lifecycle.track_request();
    let answered = match (request.method.as_str(), path) {
        ("POST", "/") => insert(settings, service, sink, request, &app),
        ("GET", "/") => Err(Failure::Refused(invalid(NOT_AN_INSERT))),
        _ => Err(Failure::Refused(Refusal { status: 404, ..invalid(NOT_SERVED) })),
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
