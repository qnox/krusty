//! One flat fan-out over a list of independent tasks.
//!
//! Callers that have several levels of independent work (archives, and the files inside them)
//! flatten it into one list of tasks and run it here once, so the thread count stays at the
//! machine's parallelism instead of multiplying per level, and a task that is slower than its
//! neighbours does not strand the workers that finished their share.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The number of threads a fan-out uses.
pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// `task` of every item, in item order, on at most `workers` threads that claim the next
/// unclaimed item as they finish the last one.
pub fn map<T: Sync, R: Send>(items: &[T], workers: usize, task: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = workers.clamp(1, items.len().max(1));
    if workers == 1 {
        return items.iter().map(task).collect();
    }
    let next = AtomicUsize::new(0);
    let task = &task;
    let next = &next;
    let mut done = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(move || {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break done;
                        };
                        done.push((index, task(item)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a fan-out worker panicked"))
            .collect::<Vec<_>>()
    });
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn results_keep_item_order_on_every_worker_count() {
        let items: Vec<usize> = (0..100).collect();
        for workers in [0, 1, 3, 200] {
            assert_eq!(
                super::map(&items, workers, |item| item * 2),
                items.iter().map(|item| item * 2).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            super::map(&[] as &[usize], 4, |item| *item),
            Vec::<usize>::new()
        );
    }
}
