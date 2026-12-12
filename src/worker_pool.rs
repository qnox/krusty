//! A fixed pool of threads that drain queues of jobs.
//!
//! Running work on several threads never makes a slow compiler fast; it spends the cores a
//! machine has on work that is already independent. So the pool is deliberately plain: a process
//! has one, its size is fixed when it starts, and no job ever gets a thread of its own.
//! Every compilation in the process offers its jobs to that one pool. Nothing is divided between
//! them in advance: a thread with nothing to do takes the next job of whichever compilation has
//! one waiting, so the threads one compilation cannot use are working for another.
//! A job that belongs to no batch, such as one whole compilation a server was asked for, waits in
//! the pool's own queue. A thread starts one only when no batch has a job for it, so what has
//! started is finished, and its memory given back, before more is begun.
//! The thread that submits a batch of jobs works on that batch too, so a batch nobody helps runs
//! on its caller, in order.
//!
//! Results are handed to the caller in the order the jobs were submitted, each as soon as it and
//! every job before it has finished. What the caller builds from them therefore does not depend
//! on which job finished first.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

/// A number of threads, counting the one that submits the jobs.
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

/// The queue and the finished results the threads working on one batch share.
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

/// Empties a batch's queue when its caller leaves, so that a caller leaving with a panic is not
/// kept waiting by jobs nobody will read the result of.
struct Abandoned<'batch, I, R>(&'batch Shared<I, R>);

impl<I, R> Drop for Abandoned<'_, I, R> {
    fn drop(&mut self) {
        self.0.lock().queue.clear();
    }
}

/// What a batch shows the pool's threads: whether a job waits in its queue, and how to work on
/// that queue until it is empty.
#[derive(Clone, Copy)]
struct Offer<'batch> {
    has_queued: &'batch (dyn Fn() -> bool + Sync),
    drain: &'batch (dyn Fn() + Sync),
}

/// A batch the pool's threads may help with.
struct Offered {
    id: u64,
    offer: Offer<'static>,
    /// The pool's threads inside `offer.drain` now.
    helpers: usize,
    /// The most of them the batch takes at once.
    most_helpers: usize,
    /// Set by the caller when it leaves: no thread may start helping.
    withdrawn: bool,
    /// What a helper panicked with outside a job.
    panic: Option<Box<dyn std::any::Any + Send>>,
}

/// A job that belongs to no batch.
pub type Job = Box<dyn FnOnce() + Send>;

/// What a thread does when the pool comes to rest: see [`Pool::run_submitted`].
pub type AtRest = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Offers {
    /// Oldest first, which is the order threads look for work in.
    offered: Vec<Offered>,
    next_id: u64,
    /// Jobs that belong to no batch, oldest first.
    submitted: VecDeque<Job>,
    /// Those of them a thread is running now.
    running_submitted: usize,
    /// The callers of [`Pool::run_submitted`] whose feeder may still submit a job.
    feeding: usize,
    /// What those callers have their threads do at rest.
    at_rest: Vec<AtRest>,
    /// How many times the pool has come to rest. A thread that has nothing to do and has not
    /// seen this number runs `at_rest`.
    rests: u64,
    stopping: bool,
}

/// What a thread found to do.
enum Work {
    Help(u64, Offer<'static>),
    Run(Job),
    Rest(Vec<AtRest>),
}

#[derive(Default)]
struct Board {
    offers: Mutex<Offers>,
    /// Signalled when a batch is offered and when the pool stops.
    offered: Condvar,
    /// Signalled when a thread stops helping a batch.
    left: Condvar,
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Offers> {
        self.offers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Work for the pool until `done` says to stop: help the oldest batch that wants a thread,
    /// and with no such batch run the oldest job that belongs to none. With nothing to do, a
    /// thread rests once for each rest of the pool after the `rested` it starts from.
    fn work_until(&self, mut rested: u64, done: impl Fn(&Offers) -> bool) {
        loop {
            let mut offers = self.lock();
            let work = loop {
                if done(&offers) {
                    return;
                }
                let wanting = offers.offered.iter_mut().find(|offered| {
                    !offered.withdrawn
                        && offered.helpers < offered.most_helpers
                        && (offered.offer.has_queued)()
                });
                if let Some(offered) = wanting {
                    offered.helpers += 1;
                    break Work::Help(offered.id, offered.offer);
                }
                if let Some(job) = offers.submitted.pop_front() {
                    offers.running_submitted += 1;
                    break Work::Run(job);
                }
                if rested != offers.rests {
                    rested = offers.rests;
                    break Work::Rest(offers.at_rest.clone());
                }
                offers = self
                    .offered
                    .wait(offers)
                    .unwrap_or_else(PoisonError::into_inner);
            };
            drop(offers);
            match work {
                Work::Help(id, offer) => {
                    let outcome =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(offer.drain));
                    let mut offers = self.lock();
                    let offered = offers
                        .offered
                        .iter_mut()
                        .find(|offered| offered.id == id)
                        .expect("a batch stays offered while a thread helps it");
                    offered.helpers -= 1;
                    if let Err(panic) = outcome {
                        offered.panic.get_or_insert(panic);
                    }
                    self.left.notify_all();
                }
                Work::Run(job) => {
                    // A job that belongs to no batch has nobody to hand a panic to; it reports
                    // its own outcome, and the thread goes on to the next job.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    let mut offers = self.lock();
                    offers.running_submitted -= 1;
                    if offers.running_submitted == 0 && offers.submitted.is_empty() {
                        offers.rests += 1;
                    }
                    drop(offers);
                    // Whoever waits for the last of these jobs looks again, and every thread
                    // sees the rest.
                    self.offered.notify_all();
                }
                Work::Rest(at_rest) => {
                    for at_rest in at_rest {
                        // Like a job that belongs to no batch, it has nobody to hand a panic to.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            at_rest();
                        }));
                    }
                }
            }
        }
    }
}

/// Keeps a batch offered, and its borrows alive, until no pool thread is working on it.
struct Offering<'pool, 'batch> {
    board: &'pool Board,
    id: u64,
    batch: std::marker::PhantomData<Offer<'batch>>,
}

impl<'pool, 'batch> Offering<'pool, 'batch> {
    fn new(board: &'pool Board, offer: Offer<'batch>, most_helpers: usize) -> Self {
        // SAFETY: the pool's threads reach this reference only through the entry pushed below.
        // They call it under the board's lock while the entry is not withdrawn, or after
        // counting themselves as helpers under that lock. `withdraw`, which `Drop` runs on
        // every way out of the batch's scope, marks the entry withdrawn, waits under the same
        // lock until no helper is left, and removes it. So no call outlives `'batch`.
        let erased = unsafe { std::mem::transmute::<Offer<'batch>, Offer<'static>>(offer) };
        let mut offers = board.lock();
        let id = offers.next_id;
        offers.next_id += 1;
        offers.offered.push(Offered {
            id,
            offer: erased,
            helpers: 0,
            most_helpers,
            withdrawn: false,
            panic: None,
        });
        drop(offers);
        board.offered.notify_all();
        Offering {
            board,
            id,
            batch: std::marker::PhantomData,
        }
    }

    /// Take the batch back from the pool. Returns once no pool thread works on it.
    fn withdraw(&self) -> Option<Box<dyn std::any::Any + Send>> {
        let mut offers = self.board.lock();
        loop {
            let position = offers
                .offered
                .iter()
                .position(|offered| offered.id == self.id)?;
            offers.offered[position].withdrawn = true;
            if offers.offered[position].helpers == 0 {
                return offers.offered.remove(position).panic;
            }
            offers = self
                .board
                .left
                .wait(offers)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for Offering<'_, '_> {
    fn drop(&mut self) {
        self.withdraw();
    }
}

/// A fixed number of threads that work on whatever batches are offered to them.
pub struct Pool {
    board: Arc<Board>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Pool {
    /// A pool that runs `size` threads at once, one of them the thread that submits a batch.
    fn start(size: PoolSize) -> Pool {
        let board = Arc::new(Board::default());
        let threads = (1..size.threads())
            .map(|_| {
                let board = Arc::clone(&board);
                std::thread::Builder::new()
                    .name("krusty-worker".to_owned())
                    .spawn(move || board.work_until(0, |offers| offers.stopping))
                    .expect("the pool starts its threads")
            })
            .collect();
        Pool { board, threads }
    }

    /// The pool every compilation in this process shares: one thread for each core the process
    /// may use.
    pub fn of_process() -> &'static Pool {
        static POOL: OnceLock<Pool> = OnceLock::new();
        POOL.get_or_init(|| {
            Pool::start(PoolSize::new(
                std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
            ))
        })
    }

    /// Run `run` on every input and give each result to `consume`, on the calling thread and in
    /// input order, as soon as it and every earlier result is ready. The caller runs jobs, and
    /// so do the pool's threads that have nothing older to do, never more than `most` threads
    /// at once counting the caller.
    /// A pool thread holds what `on_thread` returns for as long as it works on these jobs; the
    /// caller is expected to hold its own already.
    ///
    /// # Panics
    /// With a job's panic, when `consume` would have received that job's result.
    pub fn run_in_order<I: Send, R: Send, T>(
        &self,
        most: PoolSize,
        inputs: Vec<I>,
        on_thread: impl Fn() -> T + Sync,
        run: impl Fn(usize, I) -> R + Sync,
        mut consume: impl FnMut(usize, R),
    ) {
        let count = inputs.len();
        if count == 0 {
            return;
        }
        let shared = Shared {
            batch: Mutex::new(Batch {
                queue: inputs.into_iter().enumerate().collect(),
                finished: (0..count).map(|_| None).collect(),
            }),
            stored: Condvar::new(),
        };
        let has_queued = || !shared.lock().queue.is_empty();
        let drain = || {
            let _held = on_thread();
            while shared.run_next(&run) {}
        };
        // No batch needs more threads than jobs, and the caller is one of them.
        let most_helpers = most.threads().min(count).min(self.threads.len() + 1) - 1;
        let offering = (most_helpers > 0).then(|| {
            let offer = Offer {
                has_queued: &has_queued,
                drain: &drain,
            };
            Offering::new(&self.board, offer, most_helpers)
        });
        // Declared after the offering, so the queue is empty before the offering waits for the
        // pool's threads to leave.
        let _abandoned = Abandoned(&shared);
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
                // Nothing else may start: the compilation is over.
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        if let Some(panic) = offering.and_then(|offering| offering.withdraw()) {
            std::panic::resume_unwind(panic)
        }
    }
}

impl Pool {
    /// Run jobs that belong to no batch. `feed` runs on a thread of its own, which is not one of
    /// the pool's and is expected to wait, not work: it hands each job it has to the function it
    /// is given. The calling thread works as one of the pool's threads until `feed` has returned
    /// and every job it handed over has finished.
    ///
    /// The pool comes to rest each time the last of these jobs finishes with none waiting, and
    /// when [`Pool::rest`] says so. Every thread of the pool, the calling thread among them,
    /// then calls `at_rest` once, as soon as it has nothing to do: a process that serves
    /// requests gives back there what its threads hold only to work faster.
    pub fn run_submitted(&self, at_rest: &AtRest, feed: impl FnOnce(&dyn Fn(Job)) + Send) {
        let board = &*self.board;
        // Taken back on every way out, so no thread calls it once this caller has left.
        struct Resting<'pool>(&'pool Board, &'pool AtRest);
        impl Drop for Resting<'_> {
            fn drop(&mut self) {
                self.0
                    .lock()
                    .at_rest
                    .retain(|at_rest| !Arc::ptr_eq(at_rest, self.1));
            }
        }
        let mut offers = board.lock();
        offers.feeding += 1;
        offers.at_rest.push(Arc::clone(at_rest));
        // The rests from here on are this caller's too, whenever its thread gets to them.
        let rested = offers.rests;
        drop(offers);
        let _resting = Resting(board, at_rest);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                // Counted down on every way out, so the caller is never left waiting for a
                // feeder that panicked.
                struct Fed<'pool>(&'pool Board);
                impl Drop for Fed<'_> {
                    fn drop(&mut self) {
                        self.0.lock().feeding -= 1;
                        self.0.offered.notify_all();
                    }
                }
                let _fed = Fed(board);
                feed(&|job| {
                    board.lock().submitted.push_back(job);
                    board.offered.notify_all();
                });
            });
            board.work_until(rested, |offers| {
                offers.feeding == 0 && offers.submitted.is_empty() && offers.running_submitted == 0
            });
        });
    }

    /// Bring the pool to rest now: each of its threads does what [`Pool::run_submitted`] was
    /// given for that, as soon as it has nothing to do.
    pub fn rest(&self) {
        self.board.lock().rests += 1;
        self.board.offered.notify_all();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.board.lock().stopping = true;
        self.board.offered.notify_all();
        for thread in self.threads.drain(..) {
            // A pool thread catches what it runs, so it has nothing to report.
            let _ = thread.join();
        }
    }
}

/// [`Pool::run_in_order`] on the pool of this process.
pub fn run_in_order<I: Send, R: Send, T>(
    most: PoolSize,
    inputs: Vec<I>,
    on_thread: impl Fn() -> T + Sync,
    run: impl Fn(usize, I) -> R + Sync,
    mut consume: impl FnMut(usize, R),
) {
    if most == PoolSize::ONE || inputs.len() < 2 {
        // Nothing here can use a second thread, so the process needs no pool for it.
        for (position, input) in inputs.into_iter().enumerate() {
            consume(position, run(position, input));
        }
        return;
    }
    Pool::of_process().run_in_order(most, inputs, on_thread, run, consume);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn size(threads: usize) -> PoolSize {
        PoolSize::new(NonZeroUsize::new(threads).expect("a pool has a thread"))
    }

    /// Run a batch on a pool of its own with as many threads as the batch may use.
    fn run_in_order<I: Send, R: Send, T>(
        most: PoolSize,
        inputs: Vec<I>,
        on_thread: impl Fn() -> T + Sync,
        run: impl Fn(usize, I) -> R + Sync,
        consume: impl FnMut(usize, R),
    ) {
        Pool::start(most).run_in_order(most, inputs, on_thread, run, consume);
    }

    /// Tracks how many jobs run at once and which threads run them.
    #[derive(Default)]
    struct Observed {
        running: AtomicUsize,
        most: AtomicUsize,
        threads: Mutex<Vec<std::thread::ThreadId>>,
    }

    impl Observed {
        fn job(&self) {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            let thread = std::thread::current().id();
            let mut threads = self.threads.lock().unwrap();
            if !threads.contains(&thread) {
                threads.push(thread);
            }
            drop(threads);
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.running.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn every_caller_of_a_pool_is_helped_by_the_same_fixed_threads() {
        let pool = Pool::start(size(3));
        let observed = Observed::default();
        let callers = std::thread::scope(|scope| {
            let running = (0..4u64)
                .map(|caller| {
                    let (pool, observed) = (&pool, &observed);
                    scope.spawn(move || {
                        let mut seen = Vec::new();
                        pool.run_in_order(
                            size(3),
                            (0..24u64).collect(),
                            || (),
                            |_, input| {
                                observed.job();
                                caller * 100 + input
                            },
                            |position, result| seen.push((position, result)),
                        );
                        let expected = (0..24).map(|input| (input as usize, caller * 100 + input));
                        assert_eq!(seen, expected.collect::<Vec<_>>());
                        std::thread::current().id()
                    })
                })
                .collect::<Vec<_>>();
            running
                .into_iter()
                .map(|caller| caller.join().expect("a caller finishes"))
                .collect::<Vec<_>>()
        });
        let threads = observed.threads.into_inner().unwrap();
        let helpers = threads.iter().filter(|thread| !callers.contains(thread));
        // Four batches at once, and still only the pool's two threads beside the callers.
        assert!(helpers.count() <= 2);
        assert!(observed.most.load(Ordering::SeqCst) <= callers.len() + 2);
    }

    #[test]
    fn a_batch_takes_no_more_of_the_pool_than_it_asked_for() {
        let pool = Pool::start(size(8));
        let observed = Observed::default();
        pool.run_in_order(
            size(2),
            vec![(); 48],
            || (),
            |_, ()| observed.job(),
            |_, ()| {},
        );
        assert!((1..=2).contains(&observed.most.load(Ordering::SeqCst)));
    }

    #[test]
    fn the_pools_threads_outlive_a_batch_and_work_on_the_next() {
        let pool = Pool::start(size(2));
        let caller = std::thread::current().id();
        // The pool's one thread, as a batch saw it. No job of the batch finishes before that
        // thread has taken one, so every batch is helped whatever the threads' timing.
        let helper_of_a_batch = || {
            let helper = Mutex::new(None);
            let seen = Condvar::new();
            pool.run_in_order(
                size(2),
                vec![(); 8],
                || (),
                |_, ()| {
                    let thread = std::thread::current().id();
                    let mut helper = helper.lock().unwrap();
                    if thread != caller {
                        *helper = Some(thread);
                        seen.notify_all();
                    }
                    while helper.is_none() {
                        helper = seen.wait(helper).unwrap();
                    }
                },
                |_, ()| {},
            );
            helper.into_inner().unwrap().expect("a job waited for it")
        };
        let first = helper_of_a_batch();
        assert_eq!(helper_of_a_batch(), first);
    }

    fn nothing_at_rest() -> AtRest {
        Arc::new(|| {})
    }

    /// The threads that have rested, and how many times in all.
    #[derive(Default)]
    struct Rested {
        by: Mutex<Vec<std::thread::ThreadId>>,
        again: Condvar,
    }

    impl Rested {
        fn at_rest(self: &Arc<Self>) -> AtRest {
            let rested = Arc::clone(self);
            Arc::new(move || {
                rested.by.lock().unwrap().push(std::thread::current().id());
                rested.again.notify_all();
            })
        }

        /// Wait until threads have rested `times` in all, and return them.
        fn after(&self, times: usize) -> Vec<std::thread::ThreadId> {
            let mut by = self.by.lock().unwrap();
            while by.len() < times {
                by = self.again.wait(by).unwrap();
            }
            by.clone()
        }
    }

    fn distinct(threads: &[std::thread::ThreadId]) -> usize {
        threads.iter().collect::<HashSet<_>>().len()
    }

    #[test]
    fn every_thread_rests_once_each_time_the_last_submitted_job_finishes() {
        let pool = Pool::start(size(3));
        let rested = Arc::new(Rested::default());
        pool.run_submitted(&rested.at_rest(), |submit| {
            submit(Box::new(|| {}));
            // One job, so one rest: the caller and the pool's two threads, each once.
            let first = rested.after(3);
            assert_eq!(distinct(&first), 3);
            submit(Box::new(|| {}));
            let second = rested.after(6);
            assert_eq!(distinct(&second[3..]), 3);
            assert_eq!(distinct(&second), 3);
        });
        assert_eq!(rested.by.lock().unwrap().len(), 6);
    }

    #[test]
    fn a_pool_told_to_rest_has_every_thread_rest_once() {
        let pool = Pool::start(size(3));
        let rested = Arc::new(Rested::default());
        pool.run_submitted(&rested.at_rest(), |_| {
            pool.rest();
            assert_eq!(distinct(&rested.after(3)), 3);
        });
        assert_eq!(rested.by.lock().unwrap().len(), 3);
    }

    #[test]
    fn no_thread_rests_for_a_caller_that_has_left() {
        let pool = Pool::start(size(3));
        let rested = Arc::new(Rested::default());
        pool.run_submitted(&rested.at_rest(), |_| {});
        pool.rest();
        let later = Arc::new(Rested::default());
        pool.run_submitted(&later.at_rest(), |_| {
            pool.rest();
            later.after(3);
        });
        assert_eq!(rested.by.lock().unwrap().len(), 0);
    }

    #[test]
    fn jobs_that_belong_to_no_batch_run_on_the_caller_and_the_pools_threads() {
        let pool = Pool::start(size(3));
        let observed = Arc::new(Observed::default());
        let finished = Arc::new(AtomicUsize::new(0));
        let feeder = Mutex::new(None);
        pool.run_submitted(&nothing_at_rest(), |submit| {
            *feeder.lock().unwrap() = Some(std::thread::current().id());
            for _ in 0..24 {
                let (observed, finished) = (Arc::clone(&observed), Arc::clone(&finished));
                submit(Box::new(move || {
                    observed.job();
                    finished.fetch_add(1, Ordering::SeqCst);
                }));
            }
        });
        // Returning means every job has finished.
        assert_eq!(finished.load(Ordering::SeqCst), 24);
        assert!((1..=3).contains(&observed.most.load(Ordering::SeqCst)));
        let feeder = feeder.into_inner().unwrap().expect("the feeder ran");
        assert!(!observed.threads.lock().unwrap().contains(&feeder));
    }

    #[test]
    fn a_submitted_job_shares_the_pool_with_the_batch_it_runs() {
        let pool = Arc::new(Pool::start(size(3)));
        let observed = Arc::new(Observed::default());
        let results = Arc::new(Mutex::new(Vec::new()));
        pool.run_submitted(&nothing_at_rest(), |submit| {
            for job in 0..4u64 {
                let (pool, observed, results) = (
                    Arc::clone(&pool),
                    Arc::clone(&observed),
                    Arc::clone(&results),
                );
                submit(Box::new(move || {
                    let mut seen = Vec::new();
                    pool.run_in_order(
                        size(3),
                        (0..16u64).collect(),
                        || (),
                        |_, input| {
                            observed.job();
                            job * 100 + input
                        },
                        |_, result| seen.push(result),
                    );
                    results.lock().unwrap().push((job, seen));
                }));
            }
        });
        let mut results = std::mem::take(&mut *results.lock().unwrap());
        results.sort();
        let expected = (0..4u64).map(|job| (job, (0..16).map(|input| job * 100 + input).collect()));
        assert_eq!(results, expected.collect::<Vec<_>>());
        // Four compilations' worth of jobs, and never more at once than the pool has threads.
        assert!((1..=3).contains(&observed.most.load(Ordering::SeqCst)));
    }

    #[test]
    fn a_submitted_job_that_panics_does_not_stop_the_others() {
        let pool = Pool::start(size(2));
        let finished = Arc::new(AtomicUsize::new(0));
        pool.run_submitted(&nothing_at_rest(), |submit| {
            for job in 0..6 {
                let finished = Arc::clone(&finished);
                submit(Box::new(move || {
                    assert!(job != 2, "the third job fails");
                    finished.fetch_add(1, Ordering::SeqCst);
                }));
            }
        });
        assert_eq!(finished.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn a_batch_of_one_thread_never_reaches_the_pool() {
        let caller = std::thread::current().id();
        super::run_in_order(
            PoolSize::ONE,
            vec![(); 8],
            || panic!("no pool thread works on this batch"),
            |_, ()| std::thread::current().id(),
            |_, thread| assert_eq!(thread, caller),
        );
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
    fn a_caller_that_panics_leaves_no_job_of_its_batch_running() {
        let pool = Pool::start(size(3));
        let started = AtomicUsize::new(0);
        let finished = AtomicUsize::new(0);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.run_in_order(
                size(3),
                vec![(); 256],
                || (),
                |_, ()| {
                    started.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    finished.fetch_add(1, Ordering::SeqCst);
                },
                |_, ()| panic!("the caller fails on the first result"),
            );
        }));
        assert!(outcome.is_err());
        // Every job that started has finished, and the rest never start.
        let started = started.load(Ordering::SeqCst);
        assert_eq!(started, finished.load(Ordering::SeqCst));
        assert!(started < 256);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(started, finished.load(Ordering::SeqCst));
    }

    #[test]
    fn each_started_thread_holds_its_own_value_while_it_runs_jobs() {
        let caller = std::thread::current().id();
        let entered = Mutex::new(Vec::new());
        let both_entered = Condvar::new();
        struct Left<'a>(&'a AtomicUsize);
        impl Drop for Left<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let left = AtomicUsize::new(0);
        Pool::start(size(3)).run_in_order(
            size(3),
            vec![(); 12],
            || {
                entered.lock().unwrap().push(std::thread::current().id());
                both_entered.notify_all();
                Left(&left)
            },
            // No job finishes before both of the pool's threads work on the batch, so both do
            // whatever the threads' timing.
            |_, ()| {
                let mut entered = entered.lock().unwrap();
                while entered.len() < 2 {
                    entered = both_entered.wait(entered).unwrap();
                }
            },
            |_, ()| {},
        );
        // A thread enters once, however many jobs it runs, and has left when the batch is done.
        let entered = entered.into_inner().unwrap();
        assert_eq!(entered.len(), 2);
        assert_ne!(entered[0], entered[1]);
        assert!(!entered.contains(&caller));
        assert_eq!(left.load(Ordering::SeqCst), 2);
    }
}
