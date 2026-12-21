use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, RwLock};

const SPINS_BEFORE_SLEEPING: usize = 1 << 12;

pub fn thread_count() -> usize {
    if let Ok(text) = std::env::var("NER_THREADS") {
        if let Ok(count) = text.trim().parse::<usize>() {
            return count.max(1);
        }
    }
    std::thread::available_parallelism().map(|count| count.get()).unwrap_or(1)
}

pub fn positive_env_or(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|text| text.trim().parse::<usize>().ok()).filter(|&count| count > 0).unwrap_or(default)
}

pub fn map<T: Send, F: Fn(usize) -> T + Sync>(tasks: usize, threads: usize, work: &F) -> Vec<T> {
    let threads = threads.min(tasks).max(1);
    if threads == 1 {
        return (0..tasks).map(work).collect();
    }
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|first_task| {
                scope.spawn(move || {
                    let mut results = Vec::new();
                    let mut task = first_task;
                    while task < tasks {
                        results.push((task, work(task)));
                        task += threads;
                    }
                    results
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

pub struct Team<'a> {
    pub member: usize,
    pub members: usize,
    steps_taken: Cell<usize>,
    shared: &'a Shared,
}

struct Shared {
    barrier: SpinBarrier,
    alternating_part_sets: [Vec<RwLock<Vec<f32>>>; 2],
}

pub fn run_team<T, F: Fn(&Team) -> T + Sync>(members: usize, work: &F) -> T {
    let members = members.max(1);
    let part_set = || (0..members).map(|_| RwLock::new(Vec::new())).collect();
    let shared = Shared { barrier: SpinBarrier::new(members), alternating_part_sets: [part_set(), part_set()] };
    let shared = &shared;
    std::thread::scope(|scope| {
        for member in 1..members {
            scope.spawn(move || {
                work(&Team { member, members, steps_taken: Cell::new(0), shared });
            });
        }
        work(&Team { member: 0, members, steps_taken: Cell::new(0), shared })
    })
}

impl Team<'_> {
    pub fn gather<P, J>(&self, part: P, join: J) -> Vec<f32>
    where
        P: FnOnce(usize, usize) -> Vec<f32>,
        J: FnOnce(&[&[f32]]) -> Vec<f32>,
    {
        let mine = part(self.member, self.members);
        if self.members == 1 {
            return join(&[&mine]);
        }
        let set = &self.shared.alternating_part_sets[self.steps_taken.get() % 2];
        self.steps_taken.set(self.steps_taken.get() + 1);
        *set[self.member].write().unwrap() = mine;
        self.shared.barrier.wait();
        let guards: Vec<_> = set.iter().map(|part| part.read().unwrap()).collect();
        let parts: Vec<&[f32]> = guards.iter().map(|guard| guard.as_slice()).collect();
        join(&parts)
    }
}

struct SpinBarrier {
    members: usize,
    arrived: AtomicUsize,
    round: AtomicUsize,
    sleepers: Mutex<()>,
    round_started: Condvar,
}

impl SpinBarrier {
    fn new(members: usize) -> SpinBarrier {
        SpinBarrier { members, arrived: AtomicUsize::new(0), round: AtomicUsize::new(0), sleepers: Mutex::new(()), round_started: Condvar::new() }
    }

    fn wait(&self) {
        let round = self.round.load(Ordering::Acquire);
        if self.arrived.fetch_add(1, Ordering::AcqRel) + 1 == self.members {
            self.arrived.store(0, Ordering::Relaxed);
            let guard = self.sleepers.lock().unwrap();
            self.round.fetch_add(1, Ordering::Release);
            drop(guard);
            self.round_started.notify_all();
            return;
        }
        for _ in 0..SPINS_BEFORE_SLEEPING {
            if self.round.load(Ordering::Acquire) != round {
                return;
            }
            std::hint::spin_loop();
        }
        let mut guard = self.sleepers.lock().unwrap();
        while self.round.load(Ordering::Acquire) == round {
            guard = self.round_started.wait(guard).unwrap();
        }
    }
}

pub fn share(count: usize, member: usize, members: usize) -> Range<usize> {
    let per_member = count.div_ceil(members.max(1));
    (member * per_member).min(count)..((member + 1) * per_member).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_in_task_order() {
        assert_eq!(map(10, 3, &|i| i * i), (0..10).map(|i| i * i).collect::<Vec<_>>());
        assert_eq!(map(0, 4, &|i| i), Vec::<usize>::new());
    }

    #[test]
    fn teams_join_every_members_part_in_member_order() {
        for members in [1, 3] {
            let total = run_team(members, &|team: &Team| {
                let first = team.gather(|member, _| vec![member as f32; 2], |parts| parts.concat());
                let second = team.gather(|member, members| vec![first.iter().sum::<f32>() * (member + members) as f32], |parts| parts.concat());
                let third = team.gather(|member, _| vec![member as f32], |parts| parts.concat());
                second.iter().sum::<f32>() + third.iter().sum::<f32>()
            });
            assert_eq!(total, if members == 1 { 0.0 } else { 75.0 });
        }
    }

    #[test]
    fn shares_cover_everything_in_order() {
        assert_eq!((0..3).map(|member| share(7, member, 3)).collect::<Vec<_>>(), vec![0..3, 3..6, 6..7]);
        assert_eq!(share(2, 2, 3), 2..2);
    }
}
