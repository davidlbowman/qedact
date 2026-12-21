//! Work spread over scoped threads.
//!
//! Starting a thread costs far more than waking one, so a pass through the model starts its
//! threads once, as a `Team` whose members take each step together. Between steps a member
//! spins a little before it sleeps, since most waits are short.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, RwLock};

/// How long a waiting member spins before it sleeps.
const SPINS: usize = 1 << 12;

/// How many threads to use: the processors there are, or `NER_THREADS` if that is set.
pub fn threads() -> usize {
    if let Ok(text) = std::env::var("NER_THREADS") {
        if let Ok(count) = text.trim().parse::<usize>() {
            return count.max(1);
        }
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// `work(i)` for each `i` below `tasks`, on up to `threads` threads, in order of `i`.
pub fn map<T: Send, F: Fn(usize) -> T + Sync>(tasks: usize, threads: usize, work: &F) -> Vec<T> {
    let threads = threads.min(tasks).max(1);
    if threads == 1 {
        return (0..tasks).map(work).collect();
    }
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|first| {
                scope.spawn(move || {
                    let mut out = Vec::new();
                    let mut task = first;
                    while task < tasks {
                        out.push((task, work(task)));
                        task += threads;
                    }
                    out
                })
            })
            .collect();
        let mut all = Vec::with_capacity(tasks);
        for handle in handles {
            all.extend(handle.join().unwrap());
        }
        all
    });
    done.sort_by_key(|(task, _)| *task);
    done.into_iter().map(|(_, value)| value).collect()
}

/// One member of a team of threads that take steps together.
pub struct Team<'a> {
    /// This member's number, below `size`.
    pub me: usize,
    pub size: usize,
    /// How many steps this member has taken.
    steps: Cell<usize>,
    shared: &'a Shared,
}

/// Two sets of parts, one per member, for steps in turn: while some still read one step's set,
/// others may write the next step's into the other.
struct Shared {
    barrier: SpinBarrier,
    parts: [Vec<RwLock<Vec<f32>>>; 2],
}

/// Runs `work` on each member of a team of `size` threads, and gives member 0's result.
pub fn team<T, F: Fn(&Team) -> T + Sync>(size: usize, work: &F) -> T {
    let size = size.max(1);
    let slots = || (0..size).map(|_| RwLock::new(Vec::new())).collect();
    let shared = Shared {
        barrier: SpinBarrier { size, arrived: AtomicUsize::new(0), round: AtomicUsize::new(0), lock: Mutex::new(()), woken: Condvar::new() },
        parts: [slots(), slots()],
    };
    let shared = &shared;
    std::thread::scope(|scope| {
        for me in 1..size {
            scope.spawn(move || {
                work(&Team { me, size, steps: Cell::new(0), shared });
            });
        }
        work(&Team { me: 0, size, steps: Cell::new(0), shared })
    })
}

impl Team<'_> {
    /// One step: each member computes its part, `part(me, size)`, then joins every member's
    /// part, in order of their members, into the whole result.
    pub fn gather<P, J>(&self, part: P, join: J) -> Vec<f32>
    where
        P: FnOnce(usize, usize) -> Vec<f32>,
        J: FnOnce(&[&[f32]]) -> Vec<f32>,
    {
        let mine = part(self.me, self.size);
        if self.size == 1 {
            return join(&[&mine]);
        }
        let set = &self.shared.parts[self.steps.get() % 2];
        self.steps.set(self.steps.get() + 1);
        // Nobody reads this set now: each member read it two steps ago, before the last wait.
        *set[self.me].write().unwrap() = mine;
        self.shared.barrier.wait();
        let guards: Vec<_> = set.iter().map(|p| p.read().unwrap()).collect();
        let views: Vec<&[f32]> = guards.iter().map(|g| g.as_slice()).collect();
        join(&views)
    }
}

/// Waits until all `size` members have arrived: the last to arrive starts the next round.
struct SpinBarrier {
    size: usize,
    arrived: AtomicUsize,
    round: AtomicUsize,
    lock: Mutex<()>,
    woken: Condvar,
}

impl SpinBarrier {
    fn wait(&self) {
        let round = self.round.load(Ordering::Acquire);
        if self.arrived.fetch_add(1, Ordering::AcqRel) + 1 == self.size {
            self.arrived.store(0, Ordering::Relaxed);
            // Under the lock, so that no sleeper misses the change.
            let guard = self.lock.lock().unwrap();
            self.round.fetch_add(1, Ordering::Release);
            drop(guard);
            self.woken.notify_all();
            return;
        }
        for _ in 0..SPINS {
            if self.round.load(Ordering::Acquire) != round {
                return;
            }
            std::hint::spin_loop();
        }
        let mut guard = self.lock.lock().unwrap();
        while self.round.load(Ordering::Acquire) == round {
            guard = self.woken.wait(guard).unwrap();
        }
    }
}

/// The share of `count` items that member `me` of `size` takes: a contiguous range.
pub fn share(count: usize, me: usize, size: usize) -> std::ops::Range<usize> {
    let per = count.div_ceil(size.max(1));
    (me * per).min(count)..((me + 1) * per).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_in_order() {
        assert_eq!(map(10, 3, &|i| i * i), (0..10).map(|i| i * i).collect::<Vec<_>>());
        assert_eq!(map(0, 4, &|i| i), Vec::<usize>::new());
    }

    #[test]
    fn teams_join_parts() {
        for size in [1, 3] {
            let total = team(size, &|t: &Team| {
                let first = t.gather(|me, _| vec![me as f32; 2], |parts| parts.concat());
                let second = t.gather(|me, n| vec![first.iter().sum::<f32>() * (me + n) as f32], |parts| parts.concat());
                let third = t.gather(|me, _| vec![me as f32], |parts| parts.concat());
                second.iter().sum::<f32>() + third.iter().sum::<f32>()
            });
            // Parts 0, 1, 2 twice sum to 6; then 6 × (3 + 4 + 5), and 0 + 1 + 2.
            assert_eq!(total, if size == 1 { 0.0 } else { 75.0 });
        }
    }

    #[test]
    fn shares_cover_everything() {
        assert_eq!((0..3).map(|me| share(7, me, 3)).collect::<Vec<_>>(), vec![0..3, 3..6, 6..7]);
        assert_eq!(share(2, 2, 3), 2..2);
    }
}
