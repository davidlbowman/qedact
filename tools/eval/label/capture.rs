use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cli::{fail, Flags};
use http::{Limits, Request, Response};
use otlp::Signal;

use crate::{private_file, PRIVACY_WARNING};

const DEFAULT_LISTEN: &str = "127.0.0.1:4319";
const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 64 * 1024 * 1024;
const CONNECTIONS: usize = 8;
const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);
const TIME_TO_ANSWER_THE_LAST_REQUEST: Duration = Duration::from_millis(300);

struct Options {
    out: String,
    listen: String,
    requests: Option<usize>,
}

fn parse_options(mut flags: Flags) -> Options {
    let mut options = Options { out: String::new(), listen: DEFAULT_LISTEN.to_string(), requests: None };
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--out" => options.out = flags.value(&flag),
            "--listen" => options.listen = flags.value(&flag),
            "--requests" => options.requests = Some(flags.number(&flag)),
            _ => flags.unknown(&flag),
        }
    }
    if options.out.is_empty() {
        fail("capture needs --out DIR");
    }
    options
}

fn is_loopback(address: &str) -> bool {
    address.starts_with("127.") || address.starts_with("localhost:") || address.starts_with("[::1]:")
}

pub fn run(flags: Flags) {
    let options = parse_options(flags);
    private_file::create_folder(&options.out).unwrap_or_else(|error| fail(&error));
    if !is_loopback(&options.listen) {
        eprintln!("label: {} takes connections from other machines; 127.0.0.1 keeps capture to this one", options.listen);
    }
    eprintln!("{PRIVACY_WARNING}");
    println!("capture: saving OTLP/HTTP sent to http://{} in {}", options.listen, options.out);
    let saved = AtomicUsize::new(0);
    let limits = Limits { max_head: MAX_HEAD, max_body: MAX_BODY };
    let served = http::serve(&options.listen, CONNECTIONS, limits, IDLE_CONNECTION_TIMEOUT, |request| answer(&options, &saved, request));
    if let Err(error) = served {
        fail(&format!("listen on {}: {error}", options.listen));
    }
}

fn answer(options: &Options, saved: &AtomicUsize, request: &Request) -> Response {
    let Some(signal) = Signal::from_http_path(request.path()) else {
        return Response::text(404, "not an OTLP/HTTP path");
    };
    if request.method != "POST" {
        return Response::text(405, "use POST");
    }
    let is_json = request.headers.get("Content-Type").is_some_and(|content_type| content_type.starts_with("application/json"));
    let protobuf = match protobuf_body(signal, request, is_json) {
        Ok(protobuf) => protobuf,
        Err(reason) => return Response::text(400, &reason),
    };
    let number = saved.fetch_add(1, Ordering::SeqCst) + 1;
    let path = format!("{}/{number:06}-{}.pb", options.out, signal.name());
    if let Err(error) = private_file::write_new(&path, &protobuf, false) {
        return Response::text(500, &error);
    }
    println!("capture: {path}");
    if options.requests.is_some_and(|limit| number >= limit) {
        println!("capture: saved {number} requests");
        exit_after_answering();
    }
    if is_json {
        Response::new(200, "application/json", otlp::json::encode_response(signal, None).into_bytes())
    } else {
        Response::new(200, "application/x-protobuf", otlp::encode_response(None))
    }
}

fn exit_after_answering() {
    std::thread::spawn(|| {
        std::thread::sleep(TIME_TO_ANSWER_THE_LAST_REQUEST);
        std::process::exit(0);
    });
}

fn protobuf_body(signal: Signal, request: &Request, is_json: bool) -> Result<Vec<u8>, String> {
    let body = match request.headers.get("Content-Encoding").map(str::trim) {
        None | Some("") | Some("identity") => Cow::Borrowed(request.body.as_slice()),
        Some("gzip") => Cow::Owned(gzip::decompress(&request.body, MAX_BODY).map_err(|error| format!("bad gzip: {error:?}"))?),
        Some(other) => return Err(format!("unsupported Content-Encoding {other}")),
    };
    if is_json {
        otlp::json::decode(signal, &body).map_err(|error| format!("not OTLP/JSON: {error:?}"))
    } else {
        Ok(body.into_owned())
    }
}
