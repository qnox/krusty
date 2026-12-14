//! The declarations, bodies and reference bindings of one set of KLIB inputs, shared by every
//! compilation that opens that set.
//!
//! They are built from the archives' content and the role each input assembly gave them, and are
//! read-only afterwards, so a compilation that opens the same inputs again reuses the build instead
//! of decoding every fragment and signing every declaration once more. The key is the exact
//! generation of each archive (its content fingerprint, canonical path and role) with the facts of
//! the input set that shape the build; nothing a compilation interns while it runs is shared.
//!
//! A build is kept only for an input set that has been opened before. Most sets a long-lived
//! process sees are opened once: a module's own dependency KLIBs, written for that compilation,
//! never come back, yet each such set's build holds the whole target stdlib it was assembled with.
//! Keeping those evicts nothing useful and holds a stdlib build per set until it ages out. The
//! first open of a set records only its key; the second open builds the set again and keeps it,
//! so a set every compilation opens (a target's stdlib) is built twice in the process's life and
//! shared from then on.

use std::sync::{Arc, Mutex, OnceLock};

use super::archives::KlibLibrariesOpenError;
use super::declaration_bodies::KlibSignatureLink;
use super::target_intrinsics::TargetIntrinsicPlatform;
use super::SharedKlibParts;
use crate::libraries::DependencyBodyProviderSnapshot;
use crate::lru::LruCache;

/// Input sets kept resident: the target stdlib sets of recent compilations.
const RESIDENT_INPUT_SETS: usize = 16;

/// Input sets remembered as opened once, by key alone, so their next open is kept.
const OPENED_ONCE_INPUT_SETS: usize = 256;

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
    resident: Mutex<Resident<SharedLibrariesKey>>,
}

/// Which input sets keep their build.
struct Resident<K> {
    /// The kept builds, of sets opened more than once.
    built: LruCache<K, BuildSlot>,
    /// Sets opened once, whose build was not kept.
    opened_once: LruCache<K, ()>,
}

impl<K: Eq + std::hash::Hash + Clone> Resident<K> {
    fn new() -> Self {
        Self {
            built: LruCache::new_fixed(RESIDENT_INPUT_SETS),
            opened_once: LruCache::new_fixed(OPENED_ONCE_INPUT_SETS),
        }
    }

    /// The slot that keeps `key`'s build, or `None` on the set's first open, which builds it for
    /// itself alone.
    fn slot(&mut self, key: K) -> Option<BuildSlot> {
        if let Some(slot) = self.built.get(&key) {
            return Some(Arc::clone(slot));
        }
        if self.opened_once.remove(&key).is_none() {
            self.opened_once.insert(key, ());
            return None;
        }
        let slot = BuildSlot::default();
        self.built.insert(key, Arc::clone(&slot));
        Some(slot)
    }
}

impl SharedLibraries {
    /// The builds every compilation in this process shares.
    pub(super) fn process() -> &'static Self {
        static PROCESS: OnceLock<SharedLibraries> = OnceLock::new();
        PROCESS.get_or_init(|| Self {
            resident: Mutex::new(Resident::new()),
        })
    }

    /// The build for `key`: built for this open alone the first time the set is opened, then built
    /// once more and shared by every later open. A failed build is not kept, so the next open
    /// reports it again.
    pub(super) fn get_or_build(
        &self,
        key: SharedLibrariesKey,
        build: impl FnOnce() -> Result<SharedKlibParts, KlibLibrariesOpenError>,
    ) -> Result<SharedKlibParts, KlibLibrariesOpenError> {
        let slot = self
            .resident
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .slot(key);
        let Some(slot) = slot else {
            return build();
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

// The shared build crosses threads: a compilation on any worker reuses what another built.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SharedKlibParts>();
};

#[cfg(test)]
mod tests {
    use super::Resident;
    use std::sync::Arc;

    #[test]
    fn a_set_opened_once_is_not_kept_and_its_second_open_is() {
        let mut resident = Resident::new();
        assert!(resident.slot("once").is_none());
        let kept = resident
            .slot("once")
            .expect("the second open keeps the build");
        let shared = resident.slot("once").expect("a kept build is shared");
        assert!(Arc::ptr_eq(&kept, &shared));
        assert!(resident.slot("other").is_none());
    }
}
