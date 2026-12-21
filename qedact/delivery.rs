use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use http::Response;
use otlp::Signal;

use crate::log::{self, Field};
use crate::metrics::{Metrics, EXPORTS_DROPPED, EXPORTS_RETRIED, EXPORTS_SENT, QUEUE_CAPACITY, QUEUE_SIZE};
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
    crypto::rng::fill(&mut bytes);
    (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
}

pub struct Export {
    pub signal: Signal,
    pub gzipped_body: Vec<u8>,
}

struct Pending {
    waiting: VecDeque<Export>,
    being_sent: usize,
}

pub struct SendingQueue {
    capacity: usize,
    pub consumers: usize,
    backoff: Backoff,
    pending: Mutex<Pending>,
    changed: Condvar,
}

#[derive(Debug, PartialEq)]
pub enum DeliveryEnd {
    Sent,
    Rejected,
    RetriesExhausted,
}

impl SendingQueue {
    pub fn new(capacity: usize, consumers: usize, backoff: Backoff, metrics: &Metrics) -> SendingQueue {
        metrics.set(&QUEUE_CAPACITY, &[], capacity as f64);
        metrics.set(&QUEUE_SIZE, &[], 0.0);
        SendingQueue { capacity, consumers: consumers.max(1), backoff, pending: Mutex::new(Pending { waiting: VecDeque::new(), being_sent: 0 }), changed: Condvar::new() }
    }

    fn record_size(pending: &Pending, metrics: &Metrics) {
        metrics.set(&QUEUE_SIZE, &[], (pending.waiting.len() + pending.being_sent) as f64);
    }

    pub fn offer(&self, export: Export, metrics: &Metrics) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if pending.waiting.len() >= self.capacity {
            return false;
        }
        pending.waiting.push_back(export);
        SendingQueue::record_size(&pending, metrics);
        self.changed.notify_all();
        true
    }

    fn take(&self) -> Export {
        let mut pending = self.pending.lock().unwrap();
        loop {
            if let Some(export) = pending.waiting.pop_front() {
                pending.being_sent += 1;
                return export;
            }
            pending = self.changed.wait(pending).unwrap();
        }
    }

    fn finish(&self, metrics: &Metrics) {
        let mut pending = self.pending.lock().unwrap();
        pending.being_sent -= 1;
        SendingQueue::record_size(&pending, metrics);
        self.changed.notify_all();
    }

    pub fn consume(&self, send: &dyn Fn(&Export) -> Result<Response, String>, metrics: &Metrics) -> ! {
        loop {
            let export = self.take();
            self.deliver(&export, send, &|wait| std::thread::sleep(wait), metrics);
            self.finish(metrics);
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
            let unsent = pending.waiting.len() + pending.being_sent;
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
    Unreachable(String),
}

impl Delivery {
    pub fn hand_off(&self, signal: Signal, body: &[u8], metrics: &Metrics) -> Handoff {
        let gzipped_body = gzip::compress(body, GZIP_LEVEL_FOR_UPSTREAM);
        match &self.queue {
            None => match self.upstream.send(signal, &gzipped_body, metrics) {
                Ok(response) => Handoff::Forwarded(response),
                Err(error) => Handoff::Unreachable(error),
            },
            Some(queue) if queue.offer(Export { signal, gzipped_body }, metrics) => Handoff::Queued,
            Some(_) => Handoff::QueueFull,
        }
    }

    pub fn hand_off_own(&self, signal: Signal, body: &[u8], metrics: &Metrics) {
        let what = match signal {
            Signal::Logs => "findings",
            _ => "qedact's metrics",
        };
        match self.hand_off(signal, body, metrics) {
            Handoff::Queued => {}
            Handoff::Forwarded(response) if crate::upstream::is_success(response.status) => {}
            Handoff::Forwarded(response) => log::error(&format!("sending {what} failed"), &[("status", Field::Number(response.status as u64))]),
            Handoff::Unreachable(error) => log::error(&format!("sending {what} failed"), &[("error", Field::Text(&error))]),
            Handoff::QueueFull => {
                log::error(&format!("the sending queue is full; dropped {what}"), &[]);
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
        let queue = SendingQueue::new(10, 1, quick_backoff(Some(Duration::from_secs(60))), &metrics);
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
        let queue = SendingQueue::new(10, 1, quick_backoff(None), &metrics);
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
        let queue = SendingQueue::new(10, 1, quick_backoff(Some(Duration::from_millis(100))), &metrics);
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
        let queue = SendingQueue::new(2, 1, quick_backoff(None), &metrics);
        assert!(queue.offer(export(), &metrics));
        assert!(queue.offer(export(), &metrics));
        assert!(!queue.offer(export(), &metrics));
        let text = metrics.prometheus_text();
        assert!(text.contains("qedact_queue_size 2\n"));
        assert!(text.contains("qedact_queue_capacity 2\n"));
        assert_eq!(queue.wait_until_empty(Instant::now() + Duration::from_millis(20)), 2);
    }

    #[test]
    fn consumers_empty_the_queue() {
        static SENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let metrics: &'static Metrics = Box::leak(Box::new(Metrics::new(0)));
        let queue: &'static SendingQueue = Box::leak(Box::new(SendingQueue::new(100, 3, quick_backoff(None), metrics)));
        for _ in 0..20 {
            assert!(queue.offer(export(), metrics));
        }
        for _ in 0..queue.consumers {
            std::thread::spawn(move || {
                let send = |_: &Export| {
                    SENT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    answer(200)
                };
                queue.consume(&send, metrics)
            });
        }
        assert_eq!(queue.wait_until_empty(Instant::now() + Duration::from_secs(10)), 0);
        assert_eq!(SENT.load(std::sync::atomic::Ordering::SeqCst), 20);
    }
}
