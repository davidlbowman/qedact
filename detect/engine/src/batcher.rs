use std::collections::HashMap;
use std::sync::{Condvar, Mutex};

use crate::detect::Hit;

const MOST_TEXTS_PER_BATCH: usize = 256;

pub type ReadTexts<'a> = &'a dyn Fn(&[&str]) -> Vec<Vec<Hit>>;

pub struct Batcher {
    queue: Mutex<Queue>,
    batch_done: Condvar,
}

struct Queue {
    next_job_id: u64,
    waiting_jobs: Vec<(u64, Vec<String>)>,
    answers: HashMap<u64, Vec<Vec<Hit>>>,
    batch_running: bool,
}

impl Batcher {
    pub fn new() -> Batcher {
        let queue = Queue { next_job_id: 0, waiting_jobs: Vec::new(), answers: HashMap::new(), batch_running: false };
        Batcher { queue: Mutex::new(queue), batch_done: Condvar::new() }
    }

    pub fn run_with_queued(&self, texts: Vec<String>, read: ReadTexts) -> Vec<Vec<Hit>> {
        let mut queue = self.queue.lock().unwrap();
        let job_id = queue.next_job_id;
        queue.next_job_id += 1;
        queue.waiting_jobs.push((job_id, texts));
        loop {
            if let Some(answer) = queue.answers.remove(&job_id) {
                return answer;
            }
            if queue.batch_running {
                queue = self.batch_done.wait(queue).unwrap();
                continue;
            }
            let jobs_taken = jobs_in_next_batch(&queue.waiting_jobs);
            let jobs: Vec<(u64, Vec<String>)> = queue.waiting_jobs.drain(..jobs_taken).collect();
            queue.batch_running = true;
            drop(queue);
            let batch: Vec<&str> = jobs.iter().flat_map(|(_, texts)| texts.iter().map(String::as_str)).collect();
            let mut found = read(&batch).into_iter();
            queue = self.queue.lock().unwrap();
            for (job_id, texts) in &jobs {
                let answer: Vec<Vec<Hit>> = texts.iter().map(|_| found.next().unwrap_or_default()).collect();
                queue.answers.insert(*job_id, answer);
            }
            queue.batch_running = false;
            self.batch_done.notify_all();
        }
    }
}

fn jobs_in_next_batch(waiting_jobs: &[(u64, Vec<String>)]) -> usize {
    let mut jobs_taken = 0;
    let mut texts_taken = 0;
    while jobs_taken < waiting_jobs.len() {
        let texts = waiting_jobs[jobs_taken].1.len();
        if jobs_taken > 0 && texts_taken + texts > MOST_TEXTS_PER_BATCH {
            break;
        }
        texts_taken += texts;
        jobs_taken += 1;
    }
    jobs_taken
}

#[cfg(test)]
mod tests {
    use super::Batcher;
    use crate::detect::Hit;

    fn one_hit_as_long_as_each_text(texts: &[&str]) -> Vec<Vec<Hit>> {
        let whole_text = |text: &&str| Hit { start: 0, end: text.len(), entity: "PERSON".to_string(), score: 1.0, detector: "fake".to_string() };
        texts.iter().map(|text| vec![whole_text(text)]).collect()
    }

    #[test]
    fn answers_each_concurrent_caller_with_its_own_texts() {
        let batcher = Batcher::new();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (1..=8usize)
                .map(|caller| {
                    let batcher = &batcher;
                    scope.spawn(move || {
                        for round in 0..50 {
                            let texts: Vec<String> = (0..caller + round % 3).map(|k| "x".repeat(caller * 10 + k)).collect();
                            let answer = batcher.run_with_queued(texts.clone(), &one_hit_as_long_as_each_text);
                            assert_eq!(answer.len(), texts.len());
                            for (text, hits) in texts.iter().zip(&answer) {
                                assert_eq!(hits[0].end, text.len());
                            }
                        }
                    })
                })
                .collect();
            for worker in workers {
                worker.join().unwrap();
            }
        });
    }
}
