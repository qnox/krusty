//! Checks that cells are always borrowed in one order.
//!
//! Two threads that each hold one cell and wait for the other's never finish. Whether that can
//! happen does not depend on timing: it can exactly when one borrow takes cell B while A is held
//! and another takes A while B is held, directly or through a longer chain. So every borrow made
//! while another cell is held records an order between the two, and a borrow that would close a
//! chain back on itself panics. One thread is enough to find the pair, so every test that borrows
//! cells checks the order, whether or not it runs threads.
//!
//! The check is built for tests only (the crate's own, and those of every crate that asks for
//! `test-support`). A production build compiles the same calls to nothing.

#[cfg(any(test, feature = "test-support"))]
pub(super) use checked::{CellOrder, Held};
#[cfg(not(any(test, feature = "test-support")))]
pub(super) use unchecked::{CellOrder, Held};

#[cfg(not(any(test, feature = "test-support")))]
mod unchecked {
    use std::panic::Location;

    #[derive(Debug, Default)]
    pub(in super::super) struct CellOrder;

    pub(in super::super) struct Held;

    impl CellOrder {
        #[inline(always)]
        pub(in super::super) fn enter(&self, _site: &'static Location<'static>) -> Held {
            Held
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod checked {
    use crate::fx_hash::HashMap;
    use std::cell::RefCell;
    use std::panic::Location;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    type Site = &'static Location<'static>;

    static NEXT_CELL: AtomicU64 = AtomicU64::new(1);

    /// Where an order between two cells was first seen: the borrow that held the earlier cell,
    /// and the borrow that took the later one meanwhile.
    #[derive(Clone, Copy)]
    struct Seen {
        held: Site,
        borrowed: Site,
    }

    #[derive(Default)]
    struct Orders {
        /// Cell → the cells borrowed while it was held.
        later: HashMap<u64, HashMap<u64, Seen>>,
        /// Cell → the cells that were held when it was borrowed.
        earlier: HashMap<u64, Vec<u64>>,
    }

    static ORDERS: Mutex<Option<Orders>> = Mutex::new(None);

    fn orders() -> MutexGuard<'static, Option<Orders>> {
        ORDERS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    thread_local! {
        /// The cells this thread holds, in the order it borrowed them.
        static HELD: RefCell<Vec<(u64, Site)>> = const { RefCell::new(Vec::new()) };
    }

    impl Orders {
        /// The first step of a chain of recorded orders from `from` to `to`.
        fn first_step(&self, from: u64, to: u64) -> Option<Seen> {
            let mut visited = vec![from];
            let mut pending = self
                .later
                .get(&from)
                .into_iter()
                .flatten()
                .map(|(next, seen)| (*next, *seen))
                .collect::<Vec<_>>();
            while let Some((cell, first)) = pending.pop() {
                if cell == to {
                    return Some(first);
                }
                if visited.contains(&cell) {
                    continue;
                }
                visited.push(cell);
                let next = self.later.get(&cell).into_iter().flatten();
                pending.extend(next.map(|(next, _)| (*next, first)));
            }
            None
        }
    }

    /// One cell's place in the order.
    #[derive(Debug)]
    pub(in super::super) struct CellOrder(u64);

    impl Default for CellOrder {
        fn default() -> Self {
            Self(NEXT_CELL.fetch_add(1, Ordering::Relaxed))
        }
    }

    /// A cell this thread holds, until dropped.
    pub(in super::super) struct Held(u64);

    impl CellOrder {
        /// Record that this thread borrows the cell at `site`, before it waits for it.
        ///
        /// # Panics
        /// When the cells this thread holds have been borrowed after this one elsewhere.
        pub(in super::super) fn enter(&self, site: Site) -> Held {
            let cell = self.0;
            HELD.with(|held| {
                let mut held = held.borrow_mut();
                for &(earlier, held_site) in held.iter().filter(|(earlier, _)| *earlier != cell) {
                    let mut orders = orders();
                    let orders = orders.get_or_insert_with(Orders::default);
                    let known = orders
                        .later
                        .get(&earlier)
                        .is_some_and(|later| later.contains_key(&cell));
                    if known {
                        continue;
                    }
                    if let Some(opposite) = orders.first_step(cell, earlier) {
                        panic!(
                            "cells are borrowed in opposite orders, which lets two threads wait \
                             for each other forever: {site} borrows a cell while {held_site} \
                             holds another, but {} borrows while {} holds in the opposite order",
                            opposite.borrowed, opposite.held,
                        );
                    }
                    let seen = Seen {
                        held: held_site,
                        borrowed: site,
                    };
                    orders.later.entry(earlier).or_default().insert(cell, seen);
                    orders.earlier.entry(cell).or_default().push(earlier);
                }
                held.push((cell, site));
            });
            Held(cell)
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            // A thread that is ending has already dropped what it held.
            let _ = HELD.try_with(|held| {
                let mut held = held.borrow_mut();
                if let Some(position) = held.iter().rposition(|(cell, _)| *cell == self.0) {
                    held.remove(position);
                }
            });
        }
    }

    impl Drop for CellOrder {
        fn drop(&mut self) {
            let mut orders = orders();
            let Some(orders) = orders.as_mut() else {
                return;
            };
            for earlier in orders.earlier.remove(&self.0).unwrap_or_default() {
                if let Some(later) = orders.later.get_mut(&earlier) {
                    later.remove(&self.0);
                }
            }
            for later in orders.later.remove(&self.0).unwrap_or_default().into_keys() {
                if let Some(earlier) = orders.earlier.get_mut(&later) {
                    earlier.retain(|cell| *cell != self.0);
                }
            }
        }
    }
}
