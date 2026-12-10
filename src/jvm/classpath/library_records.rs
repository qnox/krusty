//! The normalized records a provider builds over one classpath composition.
//!
//! Everything here is derived from the composition's entries and from the compilation view, never
//! from a source file, so the set is owned apart from the per-instance class and index caches.

use super::external_identities::{
    DeclaredJavaMemberNames, ExternalCallableKey, ExternalPropertyKey,
};
use super::versioned_records::{ClassView, ResolvedTypeCache, SymbolMemos};
use super::EntryKey;
use super::{ExternalCallableRealization, ExternalPropertyRealization};
use crate::fx_hash::HashMap;
use crate::worker_cells::SharedCell;
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct LibraryRecords {
    /// Resolved `LibraryType`s by internal name. One LRU per compilation view: a record withholds
    /// `@SinceKotlin` members newer than the API version it was built for, so one compile's view
    /// never serves another's.
    pub(super) resolved_types: SharedCell<HashMap<ClassView, ResolvedTypeCache>>,
    /// The `SymbolSource` result memo. Namespace identity is part of the key so a package and a
    /// same-named classifier cannot collide.
    pub(super) symbol_memos: SharedCell<SymbolMemos>,
    /// JVM realizations behind checked identities, shared by the symbol provider and backend.
    pub(super) external_callables: SharedCell<Vec<ExternalCallableRealization>>,
    pub(super) external_callable_ids:
        SharedCell<HashMap<ExternalCallableKey, crate::fir::ExternalCallableId>>,
    pub(super) declared_java_member_names: SharedCell<DeclaredJavaMemberNames>,
    /// Physical property realizations keyed by the semantic identity published to common FIR.
    pub(super) external_properties: SharedCell<Vec<ExternalPropertyRealization>>,
    pub(super) external_property_ids:
        SharedCell<HashMap<ExternalPropertyKey, crate::fir::ExternalPropertyId>>,
}

/// Compositions kept per thread. A composition is an archive set plus stamps, so an edited jar
/// mints a new key and the stale one ages out here.
const SHARED_COMPOSITIONS_CAP: usize = 16;

/// What a record can depend on besides the compilation view: the archives with their stamps and
/// which of them are friends. A record embeds friend-dependent facts, such as the read stability
/// `cp.grants_internal_access` selects, so a main and a test compile over the same jars differ.
type Registry = Vec<(Vec<EntryKey>, Vec<bool>, Arc<LibraryRecords>)>;

thread_local! {
    static SHARED: RefCell<Registry> = const { RefCell::new(Vec::new()) };
}

/// The records of an archive-only composition, built once per thread and reused by every
/// `Classpath` over the same entries, stamps and friend entries. The worker threads of one
/// compilation share their classpath's set; the registry only decides which classpaths built on
/// this thread reuse one.
pub(super) fn shared(key: &[EntryKey], friends: &[bool]) -> Arc<LibraryRecords> {
    SHARED.with(|registry| {
        let mut registry = registry.borrow_mut();
        if let Some(position) = registry
            .iter()
            .position(|(k, f, _)| k == key && f == friends)
        {
            let hit = registry.remove(position);
            let records = hit.2.clone();
            registry.push(hit);
            return records;
        }
        if registry.len() >= SHARED_COMPOSITIONS_CAP {
            registry.remove(0);
        }
        let records = Arc::new(LibraryRecords::default());
        registry.push((key.to_vec(), friends.to_vec(), records.clone()));
        records
    })
}

impl super::Classpath {
    pub(super) fn records(&self) -> Arc<LibraryRecords> {
        self.records.borrow().clone()
    }

    /// Give this instance records of its own. A stub overlay shadows library declarations for one
    /// request, so records built under it must never reach another compilation. Records only this
    /// instance holds keep their warm entries; the overlay invalidates what it shadows.
    pub(in crate::jvm::classpath) fn detach_records(&self) {
        let mut records = self.records.borrow_mut();
        if Arc::strong_count(&records) > 1 {
            *records = Arc::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Classpath;
    use std::sync::Arc;

    const EMPTY_ZIP: &[u8] = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("krusty-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn archive_compositions_share_library_records_until_a_stub_overlay() {
        let dir = scratch("shared-records");
        let jar = dir.join("lib.jar");
        std::fs::write(&jar, EMPTY_ZIP).unwrap();
        let first = Classpath::new(vec![jar.clone()]);
        let second = Classpath::new(vec![jar.clone()]);
        assert!(Arc::ptr_eq(&first.records(), &second.records()));
        let with_directory = Classpath::new(vec![jar.clone(), dir.clone()]);
        let other_directory = Classpath::new(vec![jar.clone(), dir.clone()]);
        assert!(!Arc::ptr_eq(
            &with_directory.records(),
            &other_directory.records()
        ));
        assert!(!Arc::ptr_eq(&first.records(), &with_directory.records()));
        first.set_stub_overlay(Vec::new());
        assert!(!Arc::ptr_eq(&first.records(), &second.records()));
        std::fs::write(&jar, [EMPTY_ZIP, b"\0"].concat()).unwrap();
        let edited = Classpath::new(vec![jar]);
        assert!(!Arc::ptr_eq(&second.records(), &edited.records()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn friend_sets_do_not_share_library_records() {
        let dir = scratch("friend-records");
        let jar = dir.join("lib.jar");
        std::fs::write(&jar, EMPTY_ZIP).unwrap();
        let main = Classpath::new(vec![jar.clone()]);
        let tests = Classpath::new_with_friend_paths(vec![jar.clone()], vec![jar.clone()]);
        let tests_again = Classpath::new_with_friend_paths(vec![jar.clone()], vec![jar.clone()]);
        assert!(!Arc::ptr_eq(&main.records(), &tests.records()));
        assert!(Arc::ptr_eq(&tests.records(), &tests_again.records()));
        let scoped =
            Classpath::new(vec![jar.clone()]).with_source_friend_paths([(0, vec![jar.clone()])]);
        assert!(!Arc::ptr_eq(&main.records(), &scoped.records()));
        assert!(!Arc::ptr_eq(&tests.records(), &scoped.records()));
        std::fs::remove_dir_all(dir).ok();
    }
}
