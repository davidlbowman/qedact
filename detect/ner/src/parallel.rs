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

pub fn map<T: Send, F: Fn(usize, usize) -> T + Sync>(tasks: usize, workers: usize, work: &F) -> Vec<T> {
    let workers = workers.min(tasks).max(1);
    let next_task = AtomicUsize::new(0);
    let take_tasks = |worker: usize| {
        let mut results = Vec::new();
        loop {
            let task = next_task.fetch_add(1, Ordering::Relaxed);
            if task >= tasks {
                return results;
            }
            results.push((task, work(worker, task)));
        }
    };
    let take_tasks = &take_tasks;
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (1..workers).map(|worker| scope.spawn(move || take_tasks(worker))).collect();
        let mut all = take_tasks(0);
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
    pub fn exchange<T, F: FnOnce(&[&[f32]]) -> T>(&self, mine: Vec<f32>, with_every_part: F) -> T {
        if self.members == 1 {
            return with_every_part(&[&mine]);
        }
        let set = &self.shared.alternating_part_sets[self.steps_taken.get() % 2];
        self.steps_taken.set(self.steps_taken.get() + 1);
        *set[self.member].write().unwrap() = mine;
        self.shared.barrier.wait();
        let guards: Vec<_> = set.iter().map(|part| part.read().unwrap()).collect();
        let parts: Vec<&[f32]> = guards.iter().map(|guard| guard.as_slice()).collect();
        with_every_part(&parts)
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
    let members = members.max(1);
    count * member / members..count * (member + 1) / members
}

pub fn share_size(count: usize, member: usize, members: usize) -> usize {
    share(count, member, members).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_in_task_order() {
        assert_eq!(map(10, 3, &|_, i| i * i), (0..10).map(|i| i * i).collect::<Vec<_>>());
        assert_eq!(map(0, 4, &|_, i| i), Vec::<usize>::new());
    }

    #[test]
    fn teams_see_every_members_part_in_member_order() {
        for members in [1, 3] {
            let total = run_team(members, &|team: &Team| {
                let first = team.exchange(vec![team.member as f32; 2], |parts| parts.concat());
                let second = team.exchange(vec![first.iter().sum::<f32>() * (team.member + members) as f32], |parts| parts.concat());
                let third = team.exchange(vec![team.member as f32], |parts| parts.concat());
                second.iter().sum::<f32>() + third.iter().sum::<f32>()
            });
            assert_eq!(total, if members == 1 { 0.0 } else { 75.0 });
        }
    }

    #[test]
    fn shares_cover_everything_in_order() {
        assert_eq!((0..3).map(|member| share(7, member, 3)).collect::<Vec<_>>(), vec![0..2, 2..4, 4..7]);
        assert_eq!((0..4).map(|member| share_size(2, member, 4)).sum::<usize>(), 2);
    }
}
