//! A fixed pool of threads that drain one queue of jobs.
//!
//! Running work on several threads never makes a slow compiler fast; it spends the cores a
//! machine has on work that is already independent. So the pool is deliberately plain: its size
//! is fixed before the first job starts; every job waits in one queue; and no job ever gets a
//! thread of its own.
//! The thread that submits the jobs works on the queue too, so a pool of one runs every job on
//! the caller, in order.
//!
//! Results are handed to the caller in the order the jobs were submitted, each as soon as it and
//! every job before it has finished. What the caller builds from them therefore does not depend
//! on which job finished first.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// How many threads a pool runs, counting the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolSize(NonZeroUsize);

impl PoolSize {
    /// One thread: every job runs on the caller, in submission order.
    pub const ONE: PoolSize = PoolSize(NonZeroUsize::MIN);

    pub fn new(threads: NonZeroUsize) -> Self {
        PoolSize(threads)
    }

    pub fn threads(self) -> usize {
        self.0.get()
    }
}

/// The queue and the finished results the pool's threads share.
struct Batch<I, R> {
    queue: VecDeque<(usize, I)>,
    /// By job position: a finished job's result until the caller takes it.
    finished: Vec<Option<std::thread::Result<R>>>,
}

struct Shared<I, R> {
    batch: Mutex<Batch<I, R>>,
    /// Signalled when a result is stored.
    stored: Condvar,
}

impl<I, R> Shared<I, R> {
    fn lock(&self) -> MutexGuard<'_, Batch<I, R>> {
        self.batch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Run one queued job and store its result. `false` when the queue is empty.
    fn run_next(&self, run: &impl Fn(usize, I) -> R) -> bool {
        let Some((position, input)) = self.lock().queue.pop_front() else {
            return false;
        };
        // A job that panics still stores an answer, so the caller never waits for it forever.
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(position, input)));
        self.lock().finished[position] = Some(result);
        self.stored.notify_all();
        true
    }
}

/// Run `run` on every input with a pool of `size` threads and give each result to `consume`, on
/// the calling thread and in input order, as soon as it and every earlier result is ready.
/// Every thread the pool starts holds what `on_thread` returns for as long as it runs jobs; the
/// caller, which runs jobs too, is expected to hold its own already.
///
/// # Panics
/// With a job's panic, when `consume` would have received that job's result.
pub fn run_in_order<I: Send, R: Send, T>(
    size: PoolSize,
    inputs: Vec<I>,
    on_thread: impl Fn() -> T + Sync,
    run: impl Fn(usize, I) -> R + Sync,
    mut consume: impl FnMut(usize, R),
) {
    let count = inputs.len();
    let shared = Shared {
        batch: Mutex::new(Batch {
            queue: inputs.into_iter().enumerate().collect(),
            finished: (0..count).map(|_| None).collect(),
        }),
        stored: Condvar::new(),
    };
    std::thread::scope(|threads| {
        // The caller is one of the pool's threads, and no pool needs more threads than jobs.
        for _ in 1..size.threads().min(count) {
            threads.spawn(|| {
                let _held = on_thread();
                while shared.run_next(&run) {}
            });
        }
        for position in 0..count {
            let result = loop {
                let mut batch = shared.lock();
                if let Some(result) = batch.finished[position].take() {
                    break result;
                }
                if batch.queue.is_empty() {
                    // Another thread is running the job this result comes from.
                    while batch.finished[position].is_none() {
                        batch = shared
                            .stored
                            .wait(batch)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                } else {
                    drop(batch);
                    shared.run_next(&run);
                }
            };
            match result {
                Ok(result) => consume(position, result),
                Err(panic) => {
                    // Nothing else may start: the compilation is over.
                    shared.lock().queue.clear();
                    std::panic::resume_unwind(panic)
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn size(threads: usize) -> PoolSize {
        PoolSize::new(NonZeroUsize::new(threads).expect("a pool has a thread"))
    }

    #[test]
    fn results_arrive_in_input_order_whatever_finishes_first() {
        let mut seen = Vec::new();
        run_in_order(
            size(4),
            (0..64u64).collect(),
            || (),
            |_, input| {
                // Later jobs finish first.
                std::thread::sleep(std::time::Duration::from_micros(640 - input * 10));
                input * 2
            },
            |position, result| seen.push((position, result)),
        );
        let expected = (0..64).map(|input| (input as usize, input * 2));
        assert_eq!(seen, expected.collect::<Vec<_>>());
    }

    #[test]
    fn a_pool_never_runs_more_jobs_at_once_than_it_has_threads() {
        let running = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        run_in_order(
            size(3),
            vec![(); 48],
            || (),
            |_, ()| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(1));
                running.fetch_sub(1, Ordering::SeqCst);
            },
            |_, ()| {},
        );
        assert!((1..=3).contains(&most.load(Ordering::SeqCst)));
    }

    #[test]
    fn a_pool_of_one_runs_every_job_on_the_caller_in_order() {
        let caller = std::thread::current().id();
        let mut order = Vec::new();
        let started = Mutex::new(Vec::new());
        run_in_order(
            PoolSize::ONE,
            vec!['a', 'b', 'c'],
            || (),
            |position, input| {
                started.lock().unwrap().push(position);
                (std::thread::current().id(), input)
            },
            |_, (thread, input)| {
                assert_eq!(thread, caller);
                order.push(input);
            },
        );
        assert_eq!(order, ['a', 'b', 'c']);
        assert_eq!(*started.lock().unwrap(), [0, 1, 2]);
    }

    #[test]
    #[should_panic(expected = "the third job fails")]
    fn a_jobs_panic_reaches_the_caller() {
        run_in_order(
            size(2),
            (0..8).collect(),
            || (),
            |_, input: i32| assert!(input != 2, "the third job fails"),
            |_, ()| {},
        );
    }

    #[test]
    fn each_started_thread_holds_its_own_value_while_it_runs_jobs() {
        let caller = std::thread::current().id();
        let entered = Mutex::new(Vec::new());
        struct Left<'a>(&'a AtomicUsize);
        impl Drop for Left<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let left = AtomicUsize::new(0);
        run_in_order(
            size(3),
            vec![(); 12],
            || {
                entered.lock().unwrap().push(std::thread::current().id());
                Left(&left)
            },
            |_, ()| std::thread::sleep(std::time::Duration::from_millis(1)),
            |_, ()| {},
        );
        let entered = entered.into_inner().unwrap();
        assert_eq!(entered.len(), 2);
        assert!(!entered.contains(&caller));
        assert_eq!(left.load(Ordering::SeqCst), 2);
    }
}
