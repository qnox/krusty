//! Interior mutability for state the worker threads of one compilation share.
//!
//! A [`SharedCell`] holds one value every thread reads and writes: an identity table, a record a
//! later query must find again. A [`WorkerCell`] holds one value per worker for a cache whose
//! content is derived data: each thread fills and reads its own, so the hot lookups never wait on
//! another thread. Both are borrowed like a `RefCell` and, like one, reject a second borrow by the
//! thread that already holds the value instead of waiting for it forever. A [`ThreadEntries`] holds
//! what each thread has under construction, which no other thread may see.
//!
//! A thread that holds one cell and waits for another can wait forever for a thread doing the
//! reverse, so cells are borrowed in one order everywhere; [`lock_order`] checks it in every test.

mod lock_order;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

static NEXT_THREAD: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// This thread's number, from 1. Zero marks a cell nobody holds.
    static THREAD: u64 = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
}

fn current_thread() -> u64 {
    THREAD.with(|thread| *thread)
}

/// A value shared by every thread, borrowed by one at a time.
#[derive(Debug, Default)]
pub struct SharedCell<T> {
    holder: AtomicU64,
    order: lock_order::CellOrder,
    value: Mutex<T>,
}

/// The exclusive borrow of a [`SharedCell`] or of one worker's slot of a [`WorkerCell`].
pub struct CellGuard<'a, T> {
    value: MutexGuard<'a, T>,
    holder: &'a AtomicU64,
    _held: lock_order::Held,
}

impl<T> SharedCell<T> {
    pub fn new(value: T) -> Self {
        Self {
            holder: AtomicU64::new(0),
            order: lock_order::CellOrder::default(),
            value: Mutex::new(value),
        }
    }

    /// Borrow the value, waiting for another thread that holds it.
    ///
    /// # Panics
    /// When this thread already holds the value.
    #[track_caller]
    pub fn borrow_mut(&self) -> CellGuard<'_, T> {
        let thread = current_thread();
        let held = self.order.enter(std::panic::Location::caller());
        let value = match self.value.try_lock() {
            Ok(value) => value,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                assert_ne!(
                    self.holder.load(Ordering::Relaxed),
                    thread,
                    "a cell is borrowed again by the thread that holds it"
                );
                self.value.lock().unwrap_or_else(PoisonError::into_inner)
            }
        };
        self.holder.store(thread, Ordering::Relaxed);
        CellGuard {
            value,
            holder: &self.holder,
            _held: held,
        }
    }

    /// Borrow the value to read it. The borrow is as exclusive as [`Self::borrow_mut`].
    #[track_caller]
    pub fn borrow(&self) -> CellGuard<'_, T> {
        self.borrow_mut()
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn into_inner(self) -> T {
        self.value
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Put `value` in the cell and return what it held.
    #[track_caller]
    pub fn replace(&self, value: T) -> T {
        std::mem::replace(&mut *self.borrow_mut(), value)
    }
}

impl<T> std::ops::Deref for CellGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> std::ops::DerefMut for CellGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Drop for CellGuard<'_, T> {
    fn drop(&mut self) {
        self.holder.store(0, Ordering::Relaxed);
    }
}

/// One slot on its own cache line, so two workers' slots never share one.
#[derive(Debug)]
#[repr(align(128))]
struct Slot<T>(SharedCell<T>);

/// A value per worker thread, for a cache of derived data. A thread borrows its own value, so two
/// threads may each derive the same entry; nothing a later query must find again belongs here.
#[derive(Debug)]
pub struct WorkerCell<T> {
    slots: Box<[Slot<T>]>,
}

impl<T> WorkerCell<T> {
    /// A cell with one value from `make` for each thread the machine can run at once. More
    /// threads than that share values, each waiting for its turn.
    pub fn new(make: impl Fn() -> T) -> Self {
        let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        Self {
            slots: (0..workers)
                .map(|_| Slot(SharedCell::new(make())))
                .collect(),
        }
    }

    /// Borrow this thread's value.
    ///
    /// # Panics
    /// When this thread already holds it.
    #[track_caller]
    pub fn borrow_mut(&self) -> CellGuard<'_, T> {
        let slot = current_thread() as usize % self.slots.len();
        self.slots[slot].0.borrow_mut()
    }

    /// Borrow this thread's value to read it.
    #[track_caller]
    pub fn borrow(&self) -> CellGuard<'_, T> {
        self.borrow_mut()
    }

    /// Change every worker's value, as an invalidation must.
    pub fn for_each_mut(&self, mut change: impl FnMut(&mut T)) {
        for slot in &*self.slots {
            change(&mut slot.0.borrow_mut());
        }
    }
}

impl<T: Default> Default for WorkerCell<T> {
    fn default() -> Self {
        Self::new(T::default)
    }
}

/// Entries each thread keeps for itself while it builds something that refers back to itself. A
/// thread finds only what it put, so an unfinished value never reaches another thread, however
/// many threads there are.
#[derive(Debug)]
pub struct ThreadEntries<K, V> {
    entries: SharedCell<crate::fx_hash::HashMap<(u64, K), V>>,
}

impl<K, V> Default for ThreadEntries<K, V> {
    fn default() -> Self {
        Self {
            entries: SharedCell::default(),
        }
    }
}

impl<K: Eq + std::hash::Hash, V: Clone> ThreadEntries<K, V> {
    /// What this thread put under `key` and has not removed.
    pub fn get(&self, key: K) -> Option<V> {
        let entries = self.entries.borrow();
        entries.get(&(current_thread(), key)).cloned()
    }

    pub fn insert(&self, key: K, value: V) {
        let mut entries = self.entries.borrow_mut();
        entries.insert((current_thread(), key), value);
    }

    pub fn remove(&self, key: K) {
        let mut entries = self.entries.borrow_mut();
        entries.remove(&(current_thread(), key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_cell_serves_every_thread_the_same_value() {
        let cell = SharedCell::new(Vec::new());
        std::thread::scope(|scope| {
            for worker in 0..4 {
                let cell = &cell;
                scope.spawn(move || cell.borrow_mut().push(worker));
            }
        });
        let mut seen = cell.into_inner();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
    }

    #[test]
    #[should_panic(expected = "borrowed again by the thread that holds it")]
    fn a_shared_cell_rejects_a_second_borrow_by_its_holder() {
        let cell = SharedCell::new(0);
        let _held = cell.borrow_mut();
        let _again = cell.borrow();
    }

    #[test]
    fn cells_borrowed_in_one_order_are_accepted_every_time() {
        let (first, second, third) = (SharedCell::new(1), SharedCell::new(2), SharedCell::new(3));
        for _ in 0..2 {
            let _first = first.borrow();
            let _second = second.borrow();
            let _third = third.borrow();
        }
        let _first = first.borrow();
        let _third = third.borrow();
    }

    #[test]
    #[should_panic(expected = "cells are borrowed in opposite orders")]
    fn cells_borrowed_in_opposite_orders_are_rejected_on_one_thread() {
        let (first, second) = (SharedCell::new(1), SharedCell::new(2));
        {
            let _first = first.borrow();
            let _second = second.borrow();
        }
        let _second = second.borrow();
        let _first = first.borrow();
    }

    #[test]
    #[should_panic(expected = "cells are borrowed in opposite orders")]
    fn a_chain_of_orders_that_closes_on_itself_is_rejected() {
        let (first, second, third) = (SharedCell::new(1), SharedCell::new(2), SharedCell::new(3));
        {
            let _first = first.borrow();
            let _second = second.borrow();
        }
        {
            let _second = second.borrow();
            let _third = third.borrow();
        }
        let _third = third.borrow();
        let _first = first.borrow();
    }

    #[test]
    fn an_order_ends_with_the_cells_it_was_seen_between() {
        let kept = SharedCell::new(1);
        {
            let gone = SharedCell::new(2);
            let _kept = kept.borrow();
            let _gone = gone.borrow();
        }
        // A new cell is no party to an order a dropped one took part in.
        let new = SharedCell::new(3);
        let _new = new.borrow();
        let _kept = kept.borrow();
    }

    #[test]
    fn a_shared_cell_is_free_again_after_its_guard_drops() {
        let cell = SharedCell::new(1);
        *cell.borrow_mut() += 1;
        assert_eq!(cell.replace(7), 2);
        assert_eq!(*cell.borrow(), 7);
    }

    #[test]
    fn a_worker_cell_keeps_one_threads_value_across_borrows() {
        let cell = WorkerCell::new(Vec::new);
        cell.borrow_mut().push(1);
        cell.borrow_mut().push(2);
        assert_eq!(*cell.borrow(), [1, 2]);
    }

    #[test]
    fn a_worker_cell_change_reaches_every_workers_value() {
        let cell = WorkerCell::new(|| vec![1]);
        cell.for_each_mut(Vec::clear);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert!(cell.borrow().is_empty()));
            }
        });
    }

    #[test]
    fn a_thread_finds_only_the_entries_it_put() {
        let entries = ThreadEntries::default();
        entries.insert("building", 1);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert_eq!(entries.get("building"), None);
                entries.insert("building", 2);
                entries.remove("building");
            });
        });
        assert_eq!(entries.get("building"), Some(1));
        entries.remove("building");
        assert_eq!(entries.get("building"), None);
    }
}
