//! The declarations, bodies and reference bindings of one set of KLIB inputs, shared by every
//! compilation that opens that set.
//!
//! They are built from the archives' content and the role each input assembly gave them, and are
//! read-only afterwards, so a compilation that opens the same inputs again reuses the build instead
//! of decoding every fragment and signing every declaration once more. The key is the exact
//! generation of each archive (its content fingerprint, canonical path and role) with the facts of
//! the input set that shape the build; nothing a compilation interns while it runs is shared.

use std::sync::{Arc, Mutex, OnceLock};

use super::archives::KlibLibrariesOpenError;
use super::declaration_bodies::KlibSignatureLink;
use super::target_intrinsics::TargetIntrinsicPlatform;
use super::SharedKlibParts;
use crate::libraries::DependencyBodyProviderSnapshot;
use crate::lru::LruCache;

/// Input sets kept resident: the target stdlib sets of recent compilations.
const RESIDENT_INPUT_SETS: usize = 16;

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
    built: Mutex<LruCache<SharedLibrariesKey, BuildSlot>>,
}

impl SharedLibraries {
    /// The builds every compilation in this process shares.
    pub(super) fn process() -> &'static Self {
        static PROCESS: OnceLock<SharedLibraries> = OnceLock::new();
        PROCESS.get_or_init(|| Self {
            built: Mutex::new(LruCache::new_fixed(RESIDENT_INPUT_SETS)),
        })
    }

    /// The shared build for `key`, built once per input set. A failed build is not kept, so the
    /// next open reports it again.
    pub(super) fn get_or_build(
        &self,
        key: SharedLibrariesKey,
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
                    built.insert(key, Arc::clone(&slot));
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

// The shared build crosses threads: a compilation on any worker reuses what another built.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SharedKlibParts>();
};
