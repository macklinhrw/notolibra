//! Decoding threads. Jobs run newest first (while zooming, the level wanted
//! now matters more than the ones passed through), first paints before
//! sharper levels, and each job checks when its turn comes whether it is
//! still wanted, so a fling never leaves a backlog behind it.

use std::sync::{Arc, Condvar, Mutex};

type Job = Box<dyn FnOnce() + Send>;

/// How urgent a job is: every image's first picture before any sharper one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    First,
    Sharper,
}

#[derive(Default)]
struct Queues {
    first: Vec<Job>,
    sharper: Vec<Job>,
    stop: bool,
}

struct Shared {
    queues: Mutex<Queues>,
    ready: Condvar,
}

/// A fixed set of threads taking jobs last in, first out.
pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Pool {
    pub fn new(name: &str, threads: usize) -> Self {
        let shared = Arc::new(Shared { queues: Mutex::new(Queues::default()), ready: Condvar::new() });
        let threads = (0..threads.max(1))
            .map(|i| {
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    .spawn(move || work(&shared))
                    .expect("decoder thread")
            })
            .collect();
        Self { shared, threads }
    }

    pub fn push(&self, priority: Priority, job: impl FnOnce() + Send + 'static) {
        let mut queues = self.shared.queues.lock().unwrap();
        match priority {
            Priority::First => queues.first.push(Box::new(job)),
            Priority::Sharper => queues.sharper.push(Box::new(job)),
        }
        drop(queues);
        self.shared.ready.notify_one();
    }

    /// Jobs waiting (for measurements).
    pub fn waiting(&self) -> usize {
        let queues = self.shared.queues.lock().unwrap();
        queues.first.len() + queues.sharper.len()
    }
}

/// Decoding threads for the whole app: a third of the cores (at least two,
/// at most six), so a board of large photos decodes in parallel while the
/// UI thread and the browser keep theirs.
pub fn default_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    (cores / 3).clamp(2, 6)
}

fn work(shared: &Shared) {
    loop {
        let job = {
            let mut queues = shared.queues.lock().unwrap();
            loop {
                if queues.stop {
                    return;
                }
                if let Some(job) = queues.first.pop().or_else(|| queues.sharper.pop()) {
                    break job;
                }
                queues = shared.ready.wait(queues).unwrap();
            }
        };
        job();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.queues.lock().unwrap().stop = true;
        self.shared.ready.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn runs_newest_first_and_first_paints_before_sharper() {
        let pool = Pool::new("test-pool", 1);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel();
        // Block the only thread so the next jobs queue up behind it.
        pool.push(Priority::First, move || gate_rx.recv().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(50));
        for (priority, label) in [(Priority::Sharper, "s1"), (Priority::Sharper, "s2"), (Priority::First, "f1"), (Priority::First, "f2")] {
            let tx = tx.clone();
            pool.push(priority, move || tx.send(label).unwrap());
        }
        gate_tx.send(()).unwrap();
        let order: Vec<&str> = (0..4).map(|_| rx.recv().unwrap()).collect();
        assert_eq!(order, ["f2", "f1", "s2", "s1"]);
    }
}
