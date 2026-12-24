use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use cli::{fail, Flags};
use http::{Client, Headers, Limits, Request, Response};
use leaks::client_for;

const USAGE: &str = "crashcheck [--qedact URL] [--listen ADDRESS] [--seconds N] [--settle N]

Sends numbered log records to a qedact with a disk queue while scripts/crashcheck.sh kills it again
and again, and is the upstream it forwards them to, which refuses everything half the time. Then it
waits for the queue to empty, and fails if a record qedact accepted never arrived.

  --qedact URL      where qedact takes OTLP/HTTP (http://127.0.0.1:4318)
  --listen ADDRESS  where to be the upstream (127.0.0.1:4319)
  --seconds N       how long to send for (30)
  --settle N        the longest to wait afterwards for what is queued (60)

Exit status: 0 every accepted record arrived, 1 some were lost, 2 too few were accepted to tell.";

const EXIT_LOST: i32 = 1;
const EXIT_UNTESTED: i32 = 2;
const SENDERS: usize = 8;
const UPSTREAM_THREADS: usize = 32;
const REFUSING_SECONDS: u64 = 2;
const FEWEST_ACCEPTED: usize = 100;
const LARGEST_REQUEST: usize = 16 << 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const PAUSE_AFTER_A_FAILURE: Duration = Duration::from_millis(20);
const RECORD_MARK: &str = "crashcheck record ";
const RECORD_END: &str = " sent";

struct Options {
    qedact: String,
    listen: String,
    seconds: u64,
    settle: u64,
}

fn parse_options() -> Options {
    let mut options = Options { qedact: "http://127.0.0.1:4318".to_string(), listen: "127.0.0.1:4319".to_string(), seconds: 30, settle: 60 };
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--qedact" => options.qedact = flags.value(&flag),
            "--listen" => options.listen = flags.value(&flag),
            "--seconds" => options.seconds = flags.number(&flag),
            "--settle" => options.settle = flags.number(&flag),
            _ => flags.unknown(&flag),
        }
    }
    options
}

struct Exchange {
    started: Instant,
    is_sending: AtomicBool,
    next_record: AtomicU64,
    accepted: Mutex<BTreeSet<u64>>,
    deliveries: Mutex<BTreeMap<u64, u64>>,
    refused: AtomicU64,
}

impl Exchange {
    fn new() -> Exchange {
        Exchange {
            started: Instant::now(),
            is_sending: AtomicBool::new(true),
            next_record: AtomicU64::new(1),
            accepted: Mutex::new(BTreeSet::new()),
            deliveries: Mutex::new(BTreeMap::new()),
            refused: AtomicU64::new(0),
        }
    }

    fn is_refusing(&self) -> bool {
        self.is_sending.load(Ordering::SeqCst) && self.started.elapsed().as_secs() / REFUSING_SECONDS % 2 == 1
    }

    fn answer_as_upstream(&self, request: &Request) -> Response {
        if self.is_refusing() {
            self.refused.fetch_add(1, Ordering::SeqCst);
            return Response::text(503, "refusing for now");
        }
        let Ok(body) = gzip::decompress(&request.body, LARGEST_REQUEST) else {
            return Response::text(400, "not gzip");
        };
        let mut deliveries = self.deliveries.lock().unwrap();
        for record in records_in(&body) {
            *deliveries.entry(record).or_insert(0) += 1;
        }
        Response::text(200, "")
    }

    fn send_until_told_to_stop(&self, client: &Client) {
        let mut headers = Headers::new();
        headers.add("Content-Type", "application/json");
        while self.is_sending.load(Ordering::SeqCst) {
            let record = self.next_record.fetch_add(1, Ordering::SeqCst);
            match client.send("POST", "/v1/logs", &headers, request_with(record).as_bytes()) {
                Ok(response) if response.status == 200 => {
                    self.accepted.lock().unwrap().insert(record);
                }
                _ => std::thread::sleep(PAUSE_AFTER_A_FAILURE),
            }
        }
    }

    fn lost(&self) -> Vec<u64> {
        let deliveries = self.deliveries.lock().unwrap();
        self.accepted.lock().unwrap().iter().copied().filter(|record| !deliveries.contains_key(record)).collect()
    }
}

fn request_with(record: u64) -> String {
    format!("{{\"resourceLogs\":[{{\"scopeLogs\":[{{\"logRecords\":[{{\"body\":{{\"stringValue\":\"{RECORD_MARK}{}{RECORD_END}\"}}}}]}}]}}]}}", in_letters(record))
}

fn in_letters(record: u64) -> String {
    record.to_string().bytes().map(|digit| char::from(digit - b'0' + b'a')).collect()
}

fn from_letters(letters: &str) -> Option<u64> {
    let digits: Option<String> = letters.chars().map(|letter| ('a'..='j').contains(&letter).then(|| char::from(letter as u8 - b'a' + b'0'))).collect();
    digits?.parse().ok()
}

fn records_in(body: &[u8]) -> Vec<u64> {
    let text = String::from_utf8_lossy(body);
    text.split(RECORD_MARK).skip(1).filter_map(|rest| from_letters(rest.split_once(RECORD_END)?.0)).collect()
}

fn main() {
    let options = parse_options();
    let exchange = Exchange::new();
    let exchange = &exchange;
    let client = client_for(&options.qedact, REQUEST_TIMEOUT);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let served = http::serve(&options.listen, UPSTREAM_THREADS, Limits::default(), REQUEST_TIMEOUT, |request: &Request| exchange.answer_as_upstream(request));
            if let Err(error) = served {
                fail(&format!("listen on {}: {error}", options.listen));
            }
        });
        for _ in 0..SENDERS {
            scope.spawn(|| exchange.send_until_told_to_stop(&client));
        }
        std::thread::sleep(Duration::from_secs(options.seconds));
        exchange.is_sending.store(false, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(options.settle);
        while !exchange.lost().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        std::process::exit(report(exchange));
    });
}

fn report(exchange: &Exchange) -> i32 {
    let accepted = exchange.accepted.lock().unwrap().len();
    let lost = exchange.lost();
    let repeated = exchange.deliveries.lock().unwrap().values().filter(|&&times| times > 1).count();
    println!("{accepted} records accepted, {} lost, {repeated} delivered more than once; the upstream refused {} requests", lost.len(), exchange.refused.load(Ordering::SeqCst));
    if !lost.is_empty() {
        println!("FAIL: records {:?} were accepted and never arrived", &lost[..lost.len().min(10)]);
        return EXIT_LOST;
    }
    if accepted < FEWEST_ACCEPTED {
        println!("FAIL: fewer than {FEWEST_ACCEPTED} records were accepted, too few to tell");
        return EXIT_UNTESTED;
    }
    leaks::EXIT_PASSED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_known_by_its_number() {
        let request = request_with(100_482) + &request_with(7);
        assert_eq!(records_in(request.as_bytes()), [100_482, 7]);
        assert_eq!(records_in(b"crashcheck record <PHONE_NUMBER> sent"), Vec::<u64>::new());
    }

    #[test]
    fn a_record_accepted_but_not_delivered_is_lost() {
        let exchange = Exchange::new();
        exchange.accepted.lock().unwrap().extend([1, 2, 3]);
        exchange.deliveries.lock().unwrap().extend([(1, 1), (3, 2), (9, 1)]);
        assert_eq!(exchange.lost(), [2]);
    }
}
