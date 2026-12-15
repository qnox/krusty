//! The declarations, bodies and reference bindings of one set of KLIB inputs, shared by every
//! compilation that opens that set.
//!
//! They are built from the archives' content and the role each input assembly gave them, and are
//! read-only afterwards, so a compilation that opens the same inputs again reuses the build instead
//! of decoding every fragment and signing every declaration once more. The key is the exact
//! generation of each archive (its content fingerprint, canonical path and role) with the facts of
//! the input set that shape the build; nothing a compilation interns while it runs is shared.
//!
//! Builds are kept while the input sets used since fit the resident budget, each weighed by the
//! archives it assembles.

use std::sync::{Arc, Mutex, OnceLock};

use super::archives::KlibLibrariesOpenError;
use super::declaration_bodies::KlibSignatureLink;
use super::resident_budget::cache_budget;
use super::target_intrinsics::TargetIntrinsicPlatform;
use super::SharedKlibParts;
use crate::libraries::DependencyBodyProviderSnapshot;
use crate::weighted_lru::WeightedLru;

/// One archive's contribution to the build.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct RecordKey {
    pub(super) provider: DependencyBodyProviderSnapshot,
    pub(super) module: String,
    pub(super) compiler_builtin_owner: bool,
    pub(super) internal_friend: bool,
    pub(super) intrinsic_platform: Option<TargetIntrinsicPlatform>,
    pub(super) native_interop_library: bool,
}

/// Everything a build reads, in input order.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct SharedLibrariesKey {
    pub(super) records: Vec<RecordKey>,
    pub(super) platform_module: Option<String>,
    pub(super) signature_link: KlibSignatureLink,
}

/// One build, shared by every open that asks for it. Concurrent opens of a cold input set wait on
/// the slot instead of each building it; a failed build leaves it empty for the next open.
type BuildSlot = Arc<Mutex<Option<SharedKlibParts>>>;

pub(super) struct SharedLibraries {
    built: Mutex<WeightedLru<SharedLibrariesKey, BuildSlot>>,
}

impl SharedLibraries {
    /// The builds every compilation in this process shares.
    pub(super) fn process() -> &'static Self {
        static PROCESS: OnceLock<SharedLibraries> = OnceLock::new();
        PROCESS.get_or_init(|| Self::with_budget(cache_budget()))
    }

    fn with_budget(budget: usize) -> Self {
        Self {
            built: Mutex::new(WeightedLru::new(budget)),
        }
    }

    /// The shared build for `key`, built once per input set and kept while the sets used since fit
    /// the budget at `weight` estimated bytes each. A failed build is not kept, so the next open
    /// reports it again.
    pub(super) fn get_or_build(
        &self,
        key: SharedLibrariesKey,
        weight: usize,
        build: impl FnOnce() -> Result<SharedKlibParts, KlibLibrariesOpenError>,
    ) -> Result<SharedKlibParts, KlibLibrariesOpenError> {
        let slot = {
            let mut built = self
                .built
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match built.get(&key) {
                Some(slot) => Arc::clone(slot),
                None => {
                    let slot = BuildSlot::default();
                    built.insert(key, Arc::clone(&slot), weight);
                    slot
                }
            }
        };
        let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(parts) = slot.as_ref() {
            return Ok(parts.clone());
        }
        let parts = build()?;
        *slot = Some(parts.clone());
        Ok(parts)
    }
}

const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SharedKlibParts>();
};

#[cfg(test)]
mod tests {
    use super::{SharedLibraries, SharedLibrariesKey};
    use crate::klib_libraries::{KlibLibraries, KlibSignatureLink, SharedKlibParts};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn key(platform_module: &str) -> SharedLibrariesKey {
        SharedLibrariesKey {
            records: Vec::new(),
            platform_module: Some(platform_module.to_owned()),
            signature_link: KlibSignatureLink::default(),
        }
    }

    fn parts() -> SharedKlibParts {
        KlibLibraries::from_packages(Vec::new())
            .expect("an empty provider")
            .into_shared()
    }

    #[test]
    fn a_set_is_shared_from_its_first_reopen_while_it_fits_the_budget() {
        let shared = SharedLibraries::with_budget(10);
        let builds = AtomicUsize::new(0);
        let build = || {
            builds.fetch_add(1, Ordering::SeqCst);
            Ok(parts())
        };
        shared.get_or_build(key("a"), 4, build).unwrap();
        shared.get_or_build(key("a"), 4, build).unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_least_recently_used_sets_go_when_the_budget_is_spent() {
        let shared = SharedLibraries::with_budget(10);
        let builds = AtomicUsize::new(0);
        let build = || {
            builds.fetch_add(1, Ordering::SeqCst);
            Ok(parts())
        };
        shared.get_or_build(key("a"), 4, build).unwrap();
        shared.get_or_build(key("b"), 4, build).unwrap();
        shared.get_or_build(key("a"), 4, build).unwrap();
        shared.get_or_build(key("c"), 4, build).unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 3);
        shared.get_or_build(key("a"), 4, build).unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 3, "a was used after b");
        shared.get_or_build(key("b"), 4, build).unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 4, "b was evicted");
    }
}
