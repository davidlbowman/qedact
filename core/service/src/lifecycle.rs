use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const IN_FLIGHT_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub struct Lifecycle {
    draining: AtomicBool,
    requests_in_flight: AtomicUsize,
}

pub struct InFlight<'lifecycle>(&'lifecycle Lifecycle);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.requests_in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Lifecycle {
    pub fn new() -> Lifecycle {
        Lifecycle { draining: AtomicBool::new(false), requests_in_flight: AtomicUsize::new(0) }
    }

    pub fn is_draining(&self) -> bool {
        self.draining.load(Ordering::SeqCst)
    }

    pub fn start_draining(&self) -> bool {
        !self.draining.swap(true, Ordering::SeqCst)
    }

    pub fn track_request(&self) -> InFlight<'_> {
        self.requests_in_flight.fetch_add(1, Ordering::SeqCst);
        InFlight(self)
    }

    pub fn wait_for_requests(&self, deadline: Instant) -> usize {
        loop {
            let in_flight = self.requests_in_flight.load(Ordering::SeqCst);
            if in_flight == 0 || Instant::now() >= deadline {
                return in_flight;
            }
            std::thread::sleep(IN_FLIGHT_POLL_INTERVAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drains_once_and_waits_for_requests_in_flight() {
        let lifecycle = Lifecycle::new();
        assert!(lifecycle.start_draining());
        assert!(!lifecycle.start_draining());
        assert!(lifecycle.is_draining());
        let request = lifecycle.track_request();
        assert_eq!(lifecycle.wait_for_requests(Instant::now() + Duration::from_millis(50)), 1);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                drop(request);
            });
            assert_eq!(lifecycle.wait_for_requests(Instant::now() + Duration::from_secs(5)), 0);
        });
    }
}
