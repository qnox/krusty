//! The package index of one archive, shared by every compilation whose inputs include that
//! archive.
//!
//! Decoding an archive's package fragments and signing their declarations reads only that archive
//! and the role its input assembly gave it, so the signing of a package belongs to the archive's
//! generation and role, not to one input set. A compilation whose inputs add one case-local KLIB
//! to the platform stdlib therefore reuses the stdlib's signing for every package it has already
//! needed, and merges it with the new archive's. The key is the exact generation of the archive
//! (content fingerprint, canonical path, module) with the role facts that shape signing.

use std::sync::{Arc, Mutex, OnceLock};

use super::inventory::ArchiveIndex;
use super::resident_budget::cache_budget;
use super::shared_libraries::RecordKey;
use crate::weighted_lru::WeightedLru;

/// One archive's index, shared by every open that asks for it. Concurrent opens of a cold archive
/// wait on the slot instead of each listing it.
type IndexSlot = Arc<OnceLock<Arc<ArchiveIndex>>>;

pub(super) struct SharedSignedArchives {
    indexed: Mutex<WeightedLru<RecordKey, IndexSlot>>,
}

impl SharedSignedArchives {
    /// The indexes every compilation in this process shares.
    pub(super) fn process() -> &'static Self {
        static PROCESS: OnceLock<SharedSignedArchives> = OnceLock::new();
        PROCESS.get_or_init(|| Self {
            indexed: Mutex::new(WeightedLru::new(cache_budget())),
        })
    }

    /// The index of the archive `key` names, built once per generation and role, kept while the
    /// archives used since fit the budget at `weight` estimated bytes each.
    pub(super) fn get_or_index(
        &self,
        key: RecordKey,
        weight: usize,
        index: impl FnOnce() -> ArchiveIndex,
    ) -> Arc<ArchiveIndex> {
        let slot = {
            let mut indexed = self
                .indexed
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match indexed.get(&key) {
                Some(slot) => Arc::clone(slot),
                None => {
                    let slot = IndexSlot::default();
                    indexed.insert(key, Arc::clone(&slot), weight);
                    slot
                }
            }
        };
        Arc::clone(slot.get_or_init(|| Arc::new(index())))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::SharedSignedArchives;
    use crate::klib_libraries::inventory::ArchiveIndex;
    use crate::klib_libraries::shared_libraries::RecordKey;
    use crate::libraries::{DependencyBodyProviderRole, DependencyBodyProviderSnapshot};

    fn key(module: &str, fingerprint: u8, role: DependencyBodyProviderRole) -> RecordKey {
        RecordKey {
            provider: DependencyBodyProviderSnapshot::new(
                format!("/archives/{module}.klib").into(),
                module,
                None,
                None,
                None,
                [fingerprint; 32],
                role,
            ),
            module: module.to_owned(),
            compiler_builtin_owner: false,
            internal_friend: false,
            intrinsic_platform: None,
            native_interop_library: false,
        }
    }

    fn empty(indexings: &AtomicUsize) -> ArchiveIndex {
        indexings.fetch_add(1, Ordering::SeqCst);
        ArchiveIndex::empty()
    }

    fn store() -> SharedSignedArchives {
        SharedSignedArchives {
            indexed: std::sync::Mutex::new(crate::weighted_lru::WeightedLru::new(4)),
        }
    }

    #[test]
    fn an_archive_is_indexed_once_for_every_input_set_that_includes_it() {
        let shared = store();
        let indexings = AtomicUsize::new(0);
        let role = DependencyBodyProviderRole::Dependency;
        let first = shared.get_or_index(key("stdlib", 1, role), 1, || empty(&indexings));
        let again = shared.get_or_index(key("stdlib", 1, role), 1, || empty(&indexings));
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(indexings.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn another_generation_or_role_of_an_archive_is_indexed_on_its_own() {
        let shared = store();
        let indexings = AtomicUsize::new(0);
        let role = DependencyBodyProviderRole::Dependency;
        shared.get_or_index(key("lib", 1, role), 1, || empty(&indexings));
        shared.get_or_index(key("lib", 2, role), 1, || empty(&indexings));
        shared.get_or_index(key("lib", 1, DependencyBodyProviderRole::Friend), 1, || {
            empty(&indexings)
        });
        assert_eq!(indexings.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn concurrent_opens_of_a_cold_archive_share_one_index() {
        let shared = store();
        let indexings = AtomicUsize::new(0);
        let start = std::sync::Barrier::new(8);
        let indexed: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        shared.get_or_index(
                            key("lib", 1, DependencyBodyProviderRole::Dependency),
                            1,
                            || empty(&indexings),
                        )
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect()
        });
        assert!(indexed.iter().all(|other| Arc::ptr_eq(&indexed[0], other)));
        assert_eq!(indexings.load(Ordering::SeqCst), 1);
    }
}
