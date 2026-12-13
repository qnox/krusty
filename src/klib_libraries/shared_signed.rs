//! The signed package fragments of one archive, shared by every compilation whose inputs include
//! that archive.
//!
//! Decoding an archive's package fragments and signing their declarations reads only that archive
//! and the role its input assembly gave it. A compilation whose inputs add one case-local KLIB to
//! the platform stdlib therefore reuses the stdlib's signing and merges it with the new archive's,
//! instead of repeating it for the whole input set. The key is the exact generation of the archive
//! (content fingerprint, canonical path, module) with the role facts that shape signing.

use std::sync::{Arc, Mutex, OnceLock};

use super::archives::KlibLibrariesOpenError;
use super::inventory::{DeclaredSignatures, SignedPackage};
use super::resident_budget::CACHE_BUDGET;
use super::shared_libraries::RecordKey;
use crate::weighted_lru::WeightedLru;

/// Archives whose signed fragments stay resident: the platform stdlib and the dependencies of
/// recent compilations.
const RESIDENT_ARCHIVES: usize = 32;

/// One archive's fragments, signed, with the signatures they published.
pub(super) struct SignedArchive {
    pub(super) packages: Vec<SignedPackage>,
    pub(super) declared: DeclaredSignatures,
}

/// One signing, shared by every open that asks for it. Concurrent opens of a cold archive wait on
/// the slot instead of each signing it; a failed signing leaves it empty for the next open.
type SigningSlot = Arc<Mutex<Option<Arc<SignedArchive>>>>;

pub(super) struct SharedSignedArchives {
    signed: Mutex<WeightedLru<RecordKey, SigningSlot>>,
}

impl SharedSignedArchives {
    /// The signings every compilation in this process shares.
    pub(super) fn process() -> &'static Self {
        static PROCESS: OnceLock<SharedSignedArchives> = OnceLock::new();
        PROCESS.get_or_init(|| Self {
            signed: Mutex::new(WeightedLru::new(CACHE_BUDGET)),
        })
    }

    /// The signed fragments of the archive `key` names, signed once per generation and role, kept
    /// while the archives used since fit the budget at `weight` estimated bytes each. A failed
    /// signing is not kept, so the next open reports it again.
    pub(super) fn get_or_sign(
        &self,
        key: RecordKey,
        weight: usize,
        sign: impl FnOnce() -> Result<SignedArchive, KlibLibrariesOpenError>,
    ) -> Result<Arc<SignedArchive>, KlibLibrariesOpenError> {
        let slot = {
            let mut signed = self
                .signed
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match signed.get(&key) {
                Some(slot) => Arc::clone(slot),
                None => {
                    let slot = SigningSlot::default();
                    signed.insert(key, Arc::clone(&slot), weight);
                    slot
                }
            }
        };
        let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(archive) = slot.as_ref() {
            return Ok(Arc::clone(archive));
        }
        let archive = Arc::new(sign()?);
        *slot = Some(Arc::clone(&archive));
        Ok(archive)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::{SharedSignedArchives, SignedArchive};
    use crate::klib_libraries::archives::KlibLibrariesOpenError;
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

    fn empty(signings: &AtomicUsize) -> Result<SignedArchive, KlibLibrariesOpenError> {
        signings.fetch_add(1, Ordering::SeqCst);
        Ok(SignedArchive {
            packages: Vec::new(),
            declared: Default::default(),
        })
    }

    fn store() -> SharedSignedArchives {
        SharedSignedArchives {
            signed: std::sync::Mutex::new(crate::weighted_lru::WeightedLru::new(4)),
        }
    }

    #[test]
    fn an_archive_is_signed_once_for_every_input_set_that_includes_it() {
        let shared = store();
        let signings = AtomicUsize::new(0);
        let role = DependencyBodyProviderRole::Dependency;
        let first = shared
            .get_or_sign(key("stdlib", 1, role), 1, || empty(&signings))
            .unwrap();
        let again = shared
            .get_or_sign(key("stdlib", 1, role), 1, || empty(&signings))
            .unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(signings.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn another_generation_or_role_of_an_archive_is_signed_on_its_own() {
        let shared = store();
        let signings = AtomicUsize::new(0);
        let role = DependencyBodyProviderRole::Dependency;
        shared
            .get_or_sign(key("lib", 1, role), 1, || empty(&signings))
            .unwrap();
        shared
            .get_or_sign(key("lib", 2, role), 1, || empty(&signings))
            .unwrap();
        shared
            .get_or_sign(key("lib", 1, DependencyBodyProviderRole::Friend), 1, || {
                empty(&signings)
            })
            .unwrap();
        assert_eq!(signings.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_failed_signing_is_not_kept() {
        let shared = store();
        let signings = AtomicUsize::new(0);
        let role = DependencyBodyProviderRole::Dependency;
        let failed = shared.get_or_sign(key("lib", 1, role), 1, || {
            signings.fetch_add(1, Ordering::SeqCst);
            Err(KlibLibrariesOpenError::MissingUniqueName {
                library: "lib.klib".into(),
            })
        });
        assert!(failed.is_err());
        shared
            .get_or_sign(key("lib", 1, role), 1, || empty(&signings))
            .unwrap();
        assert_eq!(signings.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn concurrent_opens_of_a_cold_archive_share_one_signing() {
        let shared = store();
        let signings = AtomicUsize::new(0);
        let start = std::sync::Barrier::new(8);
        let signed: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        shared
                            .get_or_sign(
                                key("lib", 1, DependencyBodyProviderRole::Dependency),
                                1,
                                || empty(&signings),
                            )
                            .unwrap()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect()
        });
        assert!(signed.iter().all(|other| Arc::ptr_eq(&signed[0], other)));
        assert_eq!(signings.load(Ordering::SeqCst), 1);
    }
}
