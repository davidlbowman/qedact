use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use http::{is_success, Response};
use otlp::Signal;
use telemetry::log::{self, Field};
use telemetry::metrics::Metrics;

use crate::journal::{Damage, Entry, Journal};
use crate::metrics::{EXPORTS_DROPPED, EXPORTS_RETRIED, EXPORTS_SENT, QUEUE_BYTES, QUEUE_CAPACITY, QUEUE_DISCARDED, QUEUE_RECOVERED, QUEUE_SIZE};
use crate::upstream::{verdict, Upstream, Verdict};

const GZIP_LEVEL_FOR_UPSTREAM: u8 = 1;
const BACKOFF_MULTIPLIER: f64 = 1.5;
const BACKOFF_RANDOMIZATION: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct Backoff {
    pub initial: Duration,
    pub max_interval: Duration,
    pub max_elapsed: Option<Duration>,
}

impl Backoff {
    pub fn interval(&self, retries_so_far: u32) -> Duration {
        let grown = self.initial.as_secs_f64() * BACKOFF_MULTIPLIER.powi(retries_so_far.min(64) as i32);
        Duration::from_secs_f64(grown.min(self.max_interval.as_secs_f64()))
    }

    pub fn jittered(interval: Duration, random_unit: f64) -> Duration {
        let spread = 1.0 - BACKOFF_RANDOMIZATION + 2.0 * BACKOFF_RANDOMIZATION * random_unit.clamp(0.0, 1.0);
        Duration::from_secs_f64(interval.as_secs_f64() * spread)
    }

    pub fn allows(&self, elapsed_with_next_wait: Duration) -> bool {
        self.max_elapsed.map_or(true, |max_elapsed| elapsed_with_next_wait <= max_elapsed)
    }
}

pub fn random_unit() -> f64 {
    let mut bytes = [0u8; 8];
    crypto::random::fill(&mut bytes);
    (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
}

pub struct Export {
    pub signal: Signal,
    pub gzipped_body: Vec<u8>,
}

enum Stored {
    InMemory(Export),
    OnDisk(Entry),
}

impl Stored {
    fn size(&self) -> u64 {
        match self {
            Stored::InMemory(export) => export.gzipped_body.len() as u64,
            Stored::OnDisk(entry) => entry.size,
        }
    }
}

struct Pending {
    waiting: VecDeque<Stored>,
    being_sent: usize,
    being_stored: usize,
    bytes: u64,
}

impl Pending {
    fn held(&self) -> usize {
        self.waiting.len() + self.being_sent + self.being_stored
    }
}

pub struct Limits {
    pub requests: usize,
    pub bytes: u64,
}

pub struct SendingQueue {
    limits: Limits,
    pub consumers: usize,
    backoff: Backoff,
    journal: Option<Journal>,
    pending: Mutex<Pending>,
    changed: Condvar,
}

#[derive(Debug, PartialEq)]
pub enum DeliveryEnd {
    Sent,
    Rejected,
    RetriesExhausted,
}

#[derive(Debug, PartialEq)]
pub enum Offer {
    Queued,
    Full,
    NotStored,
}

impl SendingQueue {
    pub fn new(limits: Limits, consumers: usize, backoff: Backoff, metrics: &Metrics) -> SendingQueue {
        metrics.set(&QUEUE_CAPACITY, &[], limits.requests as f64);
        metrics.set(&QUEUE_SIZE, &[], 0.0);
        metrics.set(&QUEUE_BYTES, &[], 0.0);
        let pending = Pending { waiting: VecDeque::new(), being_sent: 0, being_stored: 0, bytes: 0 };
        SendingQueue { limits, consumers: consumers.max(1), backoff, journal: None, pending: Mutex::new(pending), changed: Condvar::new() }
    }

    pub fn on_disk(limits: Limits, consumers: usize, backoff: Backoff, folder: &str, metrics: &Metrics) -> Result<SendingQueue, String> {
        let (journal, recovery) = Journal::open(folder)?;
        let mut queue = SendingQueue::new(limits, consumers, backoff, metrics);
        metrics.add(&QUEUE_RECOVERED, &[], recovery.entries.len() as f64);
        metrics.add(&QUEUE_DISCARDED, &[("reason", "torn")], recovery.torn as f64);
        metrics.add(&QUEUE_DISCARDED, &[("reason", "corrupt")], recovery.corrupt as f64);
        if recovery.torn + recovery.corrupt > 0 {
            log::warn(
                "discarded damaged records from the queue folder",
                &[("torn", Field::Number(recovery.torn as u64)), ("corrupt", Field::Number(recovery.corrupt as u64))],
            );
        }
        if !recovery.entries.is_empty() {
            log::info("recovered queued requests from the queue folder", &[("requests", Field::Number(recovery.entries.len() as u64))]);
        }
        {
            let pending = queue.pending.get_mut().unwrap();
            for entry in recovery.entries {
                pending.bytes += entry.size;
                pending.waiting.push_back(Stored::OnDisk(entry));
            }
            SendingQueue::record_size(pending, metrics);
        }
        queue.journal = Some(journal);
        Ok(queue)
    }

    pub fn is_on_disk(&self) -> bool {
        self.journal.is_some()
    }

    pub fn storage_name(&self) -> &'static str {
        if self.is_on_disk() {
            "disk"
        } else {
            "memory"
        }
    }

    fn record_size(pending: &Pending, metrics: &Metrics) {
        metrics.set(&QUEUE_SIZE, &[], (pending.waiting.len() + pending.being_sent) as f64);
        metrics.set(&QUEUE_BYTES, &[], pending.bytes as f64);
    }

    pub fn offer(&self, export: Export, metrics: &Metrics) -> Offer {
        let size = export.gzipped_body.len() as u64;
        {
            let mut pending = self.pending.lock().unwrap();
            if pending.held() >= self.limits.requests || pending.bytes + size > self.limits.bytes {
                return Offer::Full;
            }
            pending.being_stored += 1;
            pending.bytes += size;
        }
        let stored = match &self.journal {
            None => Ok(Stored::InMemory(export)),
            Some(journal) => journal.write(&export).map(Stored::OnDisk),
        };
        let mut pending = self.pending.lock().unwrap();
        pending.being_stored -= 1;
        match stored {
            Ok(stored) => {
                pending.waiting.push_back(stored);
                SendingQueue::record_size(&pending, metrics);
                self.changed.notify_all();
                Offer::Queued
            }
            Err(error) => {
                pending.bytes -= size;
                drop(pending);
                log::error("writing to the queue folder failed", &[("error", Field::Text(&error.to_string()))]);
                Offer::NotStored
            }
        }
    }

    fn take(&self) -> Stored {
        let mut pending = self.pending.lock().unwrap();
        loop {
            if let Some(stored) = pending.waiting.pop_front() {
                pending.being_sent += 1;
                return stored;
            }
            pending = self.changed.wait(pending).unwrap();
        }
    }

    fn finish(&self, size: u64, metrics: &Metrics) {
        let mut pending = self.pending.lock().unwrap();
        pending.being_sent -= 1;
        pending.bytes -= size;
        SendingQueue::record_size(&pending, metrics);
        self.changed.notify_all();
    }

    fn read_from_disk(journal: &Journal, entry: &Entry, metrics: &Metrics) -> Option<Export> {
        let damage = match journal.read(entry) {
            Ok(export) => return Some(export),
            Err(damage) => damage,
        };
        let reason = match damage {
            Damage::Torn => "torn",
            Damage::Corrupt => "corrupt",
        };
        log::error("a queued request was damaged on disk; dropped it", &[("sequence", Field::Number(entry.sequence)), ("reason", Field::Text(reason))]);
        metrics.add(&QUEUE_DISCARDED, &[("reason", reason)], 1.0);
        None
    }

    pub fn consume(&self, send: &dyn Fn(&Export) -> Result<Response, String>, metrics: &Metrics) -> ! {
        let sleep = |wait| std::thread::sleep(wait);
        loop {
            let stored = self.take();
            let size = stored.size();
            match (stored, &self.journal) {
                (Stored::InMemory(export), _) => {
                    self.deliver(&export, send, &sleep, metrics);
                }
                (Stored::OnDisk(entry), Some(journal)) => {
                    if let Some(export) = SendingQueue::read_from_disk(journal, &entry, metrics) {
                        self.deliver(&export, send, &sleep, metrics);
                    }
                    journal.remove(&entry);
                }
                (Stored::OnDisk(_), None) => {}
            }
            self.finish(size, metrics);
        }
    }

    pub fn deliver(&self, export: &Export, send: &dyn Fn(&Export) -> Result<Response, String>, sleep: &dyn Fn(Duration), metrics: &Metrics) -> DeliveryEnd {
        let signal = export.signal.name();
        let first_try = Instant::now();
        let mut retries = 0;
        loop {
            let result = send(export);
            let wait = match verdict(&result) {
                Verdict::Delivered => {
                    metrics.add(&EXPORTS_SENT, &[("signal", signal)], 1.0);
                    return DeliveryEnd::Sent;
                }
                Verdict::Rejected => {
                    let status = result.as_ref().map(|response| response.status as u64).unwrap_or(0);
                    log::error("the upstream refused a request; dropped it", &[("signal", Field::Text(signal)), ("status", Field::Number(status))]);
                    metrics.add(&EXPORTS_DROPPED, &[("signal", signal), ("reason", "rejected")], 1.0);
                    return DeliveryEnd::Rejected;
                }
                Verdict::RetryLater { at_least } => Backoff::jittered(self.backoff.interval(retries), random_unit()).max(at_least.unwrap_or_default()),
            };
            if !self.backoff.allows(first_try.elapsed() + wait) {
                log::error(
                    "the upstream stayed unavailable; dropped a request",
                    &[("signal", Field::Text(signal)), ("retries", Field::Number(retries as u64)), ("seconds", Field::Number(first_try.elapsed().as_secs()))],
                );
                metrics.add(&EXPORTS_DROPPED, &[("signal", signal), ("reason", "retries_exhausted")], 1.0);
                return DeliveryEnd::RetriesExhausted;
            }
            metrics.add(&EXPORTS_RETRIED, &[("signal", signal)], 1.0);
            sleep(wait);
            retries += 1;
        }
    }

    pub fn wait_until_empty(&self, deadline: Instant) -> usize {
        let mut pending = self.pending.lock().unwrap();
        loop {
            let unsent = pending.held();
            let now = Instant::now();
            if unsent == 0 || now >= deadline {
                return unsent;
            }
            pending = self.changed.wait_timeout(pending, deadline - now).unwrap().0;
        }
    }
}

pub struct Delivery {
    pub upstream: Upstream,
    pub queue: Option<SendingQueue>,
}

pub enum Handoff {
    Forwarded(Response),
    Queued,
    QueueFull,
    NotStored,
    Unreachable(String),
}

impl Delivery {
    pub fn hand_off(&self, signal: Signal, body: &[u8], metrics: &Metrics) -> Handoff {
        let gzipped_body = gzip::compress(body, GZIP_LEVEL_FOR_UPSTREAM);
        let Some(queue) = &self.queue else {
            return match self.upstream.send(signal, &gzipped_body, metrics) {
                Ok(response) => Handoff::Forwarded(response),
                Err(error) => Handoff::Unreachable(error),
            };
        };
        match queue.offer(Export { signal, gzipped_body }, metrics) {
            Offer::Queued => Handoff::Queued,
            Offer::Full => Handoff::QueueFull,
            Offer::NotStored => Handoff::NotStored,
        }
    }

    pub fn hand_off_own(&self, signal: Signal, body: &[u8], metrics: &Metrics) {
        let what = match signal {
            Signal::Logs => "findings",
            _ => "qedact's metrics",
        };
        match self.hand_off(signal, body, metrics) {
            Handoff::Queued => {}
            Handoff::Forwarded(response) if is_success(response.status) => {}
            Handoff::Forwarded(response) => log::error(&format!("sending {what} failed"), &[("status", Field::Number(response.status as u64))]),
            Handoff::Unreachable(error) => log::error(&format!("sending {what} failed"), &[("error", Field::Text(&error))]),
            Handoff::QueueFull | Handoff::NotStored => {
                log::error(&format!("the sending queue took no more; dropped {what}"), &[]);
                metrics.add(&EXPORTS_DROPPED, &[("signal", signal.name()), ("reason", "queue_full")], 1.0);
            }
        }
    }

    pub fn consume(&self, metrics: &Metrics) {
        if let Some(queue) = &self.queue {
            queue.consume(&|export: &Export| self.upstream.send(export.signal, &export.gzipped_body, metrics), metrics);
        }
    }

    pub fn wait_until_sent(&self, deadline: Instant) -> usize {
        self.queue.as_ref().map_or(0, |queue| queue.wait_until_empty(deadline))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn quick_backoff(max_elapsed: Option<Duration>) -> Backoff {
        Backoff { initial: Duration::from_millis(10), max_interval: Duration::from_millis(30), max_elapsed }
    }

    fn export() -> Export {
        Export { signal: Signal::Logs, gzipped_body: b"x".to_vec() }
    }

    fn requests_only(requests: usize) -> Limits {
        Limits { requests, bytes: u64::MAX }
    }

    fn scratch_folder(name: &str) -> String {
        let folder = format!("{}/queue-{name}", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn deliver_everything(queue: &'static SendingQueue, metrics: &'static Metrics, sent: &'static Mutex<Vec<Vec<u8>>>) {
        for _ in 0..queue.consumers {
            std::thread::spawn(move || {
                let send = |export: &Export| {
                    sent.lock().unwrap().push(export.gzipped_body.clone());
                    answer(200)
                };
                queue.consume(&send, metrics)
            });
        }
        assert_eq!(queue.wait_until_empty(Instant::now() + Duration::from_secs(10)), 0);
    }

    fn answer(status: u16) -> Result<Response, String> {
        Ok(Response::text(status, ""))
    }

    #[test]
    fn backoff_grows_by_half_each_retry_up_to_its_ceiling() {
        let backoff = Backoff { initial: Duration::from_secs(5), max_interval: Duration::from_secs(30), max_elapsed: Some(Duration::from_secs(300)) };
        assert_eq!(backoff.interval(0), Duration::from_secs(5));
        assert_eq!(backoff.interval(1), Duration::from_secs_f64(7.5));
        assert_eq!(backoff.interval(10), Duration::from_secs(30));
        assert_eq!(Backoff::jittered(Duration::from_secs(10), 0.0), Duration::from_secs(5));
        assert_eq!(Backoff::jittered(Duration::from_secs(10), 1.0), Duration::from_secs(15));
        assert!(backoff.allows(Duration::from_secs(300)));
        assert!(!backoff.allows(Duration::from_secs(301)));
        let unlimited = Backoff { max_elapsed: None, ..backoff };
        assert!(unlimited.allows(Duration::from_secs(1_000_000)));
        let unit = random_unit();
        assert!((0.0..1.0).contains(&unit));
    }

    #[test]
    fn retries_until_the_upstream_takes_it_and_honors_retry_after() {
        let metrics = Metrics::new(0);
        let queue = SendingQueue::new(requests_only(10), 1, quick_backoff(Some(Duration::from_secs(60))), &metrics);
        let attempts = Cell::new(0);
        let send = |_: &Export| {
            attempts.set(attempts.get() + 1);
            match attempts.get() {
                1 => Err("connection refused".to_string()),
                2 => {
                    let mut busy = Response::text(503, "");
                    busy.headers.add("Retry-After", "2");
                    Ok(busy)
                }
                _ => answer(200),
            }
        };
        let waits = RefCell::new(Vec::new());
        let end = queue.deliver(&export(), &send, &|wait| waits.borrow_mut().push(wait), &metrics);
        assert_eq!(end, DeliveryEnd::Sent);
        assert_eq!(attempts.get(), 3);
        let waits = waits.into_inner();
        assert!(waits[0] >= Duration::from_millis(5) && waits[0] <= Duration::from_millis(15));
        assert!(waits[1] >= Duration::from_secs(2));
        let text = metrics.prometheus_text();
        assert!(text.contains("qedact_exports_retried_total{signal=\"logs\"} 2\n"));
        assert!(text.contains("qedact_exports_sent_total{signal=\"logs\"} 1\n"));
    }

    #[test]
    fn drops_what_the_upstream_refuses_without_retrying() {
        let metrics = Metrics::new(0);
        let queue = SendingQueue::new(requests_only(10), 1, quick_backoff(None), &metrics);
        let attempts = Cell::new(0);
        let send = |_: &Export| {
            attempts.set(attempts.get() + 1);
            answer(400)
        };
        assert_eq!(queue.deliver(&export(), &send, &|_| {}, &metrics), DeliveryEnd::Rejected);
        assert_eq!(attempts.get(), 1);
        assert!(metrics.prometheus_text().contains("qedact_exports_dropped_total{signal=\"logs\",reason=\"rejected\"} 1\n"));
    }

    #[test]
    fn gives_up_once_the_next_wait_would_pass_the_elapsed_limit() {
        let metrics = Metrics::new(0);
        let queue = SendingQueue::new(requests_only(10), 1, quick_backoff(Some(Duration::from_millis(100))), &metrics);
        let slept = Cell::new(Duration::ZERO);
        let send = |_: &Export| answer(503);
        let sleep = |wait: Duration| {
            slept.set(slept.get() + wait);
            std::thread::sleep(wait);
        };
        assert_eq!(queue.deliver(&export(), &send, &sleep, &metrics), DeliveryEnd::RetriesExhausted);
        assert!(slept.get() <= Duration::from_millis(100));
        assert!(metrics.prometheus_text().contains("reason=\"retries_exhausted\"} 1\n"));
    }

    #[test]
    fn refuses_more_than_its_capacity_and_reports_its_size() {
        let metrics = Metrics::new(0);
        let queue = SendingQueue::new(requests_only(2), 1, quick_backoff(None), &metrics);
        assert_eq!(queue.offer(export(), &metrics), Offer::Queued);
        assert_eq!(queue.offer(export(), &metrics), Offer::Queued);
        assert_eq!(queue.offer(export(), &metrics), Offer::Full);
        let text = metrics.prometheus_text();
        assert!(text.contains("qedact_queue_size 2\n"));
        assert!(text.contains("qedact_queue_capacity 2\n"));
        assert!(text.contains("qedact_queue_stored_bytes 2\n"));
        assert_eq!(queue.wait_until_empty(Instant::now() + Duration::from_millis(20)), 2);
    }

    #[test]
    fn refuses_what_would_pass_its_byte_limit() {
        let metrics = Metrics::new(0);
        let queue = SendingQueue::new(Limits { requests: 100, bytes: 10 }, 1, quick_backoff(None), &metrics);
        let sized = |size: usize| Export { signal: Signal::Logs, gzipped_body: vec![0; size] };
        assert_eq!(queue.offer(sized(6), &metrics), Offer::Queued);
        assert_eq!(queue.offer(sized(5), &metrics), Offer::Full);
        assert_eq!(queue.offer(sized(4), &metrics), Offer::Queued);
    }

    #[test]
    fn a_disk_queue_delivers_after_a_restart_what_it_held_when_it_stopped() {
        let folder = scratch_folder("restart");
        let metrics = Metrics::new(0);
        let first_run = SendingQueue::on_disk(requests_only(100), 1, quick_backoff(None), &folder, &metrics).unwrap();
        for body in [b"one".as_slice(), b"two", b"three"] {
            assert_eq!(first_run.offer(Export { signal: Signal::Traces, gzipped_body: body.to_vec() }, &metrics), Offer::Queued);
        }
        drop(first_run);
        let metrics: &'static Metrics = Box::leak(Box::new(Metrics::new(0)));
        let second_run: &'static SendingQueue = Box::leak(Box::new(SendingQueue::on_disk(requests_only(100), 1, quick_backoff(None), &folder, metrics).unwrap()));
        assert!(metrics.prometheus_text().contains("qedact_queue_recovered_total 3\n"));
        let sent: &'static Mutex<Vec<Vec<u8>>> = Box::leak(Box::new(Mutex::new(Vec::new())));
        deliver_everything(second_run, metrics, sent);
        assert_eq!(*sent.lock().unwrap(), vec![b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
        assert!(left.is_empty());
    }

    #[test]
    fn a_disk_queue_counts_recovered_requests_against_its_limits() {
        let folder = scratch_folder("limits");
        let metrics = Metrics::new(0);
        let first_run = SendingQueue::on_disk(requests_only(100), 1, quick_backoff(None), &folder, &metrics).unwrap();
        for _ in 0..3 {
            first_run.offer(export(), &metrics);
        }
        drop(first_run);
        let second_run = SendingQueue::on_disk(requests_only(3), 1, quick_backoff(None), &folder, &metrics).unwrap();
        assert_eq!(second_run.offer(export(), &metrics), Offer::Full);
    }

    #[test]
    fn a_disk_queue_that_cannot_write_answers_not_stored() {
        let folder = scratch_folder("unwritable");
        let metrics = Metrics::new(0);
        let queue = SendingQueue::on_disk(requests_only(100), 1, quick_backoff(None), &folder, &metrics).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(queue.offer(export(), &metrics), Offer::NotStored);
        assert!(metrics.prometheus_text().contains("qedact_queue_stored_bytes 0\n"));
    }

    #[test]
    fn consumers_empty_the_queue() {
        let metrics: &'static Metrics = Box::leak(Box::new(Metrics::new(0)));
        let queue: &'static SendingQueue = Box::leak(Box::new(SendingQueue::new(requests_only(100), 3, quick_backoff(None), metrics)));
        for _ in 0..20 {
            assert_eq!(queue.offer(export(), metrics), Offer::Queued);
        }
        let sent: &'static Mutex<Vec<Vec<u8>>> = Box::leak(Box::new(Mutex::new(Vec::new())));
        deliver_everything(queue, metrics, sent);
        assert_eq!(sent.lock().unwrap().len(), 20);
    }
}
