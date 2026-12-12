//! The normalized records a provider builds over one classpath composition.
//!
//! Everything here is derived from the composition's entries and from the compilation view, never
//! from a source file, so the set is owned apart from the per-instance class and index caches.

use super::external_identities::{
    DeclaredJavaMemberNames, ExternalCallableKey, ExternalPropertyKey,
};
use super::process_caches::{track, Forgets, NamesEntries};
use super::versioned_records::{ClassView, ResolvedTypeCache, SymbolMemos};
use super::EntryKey;
use super::{ExternalCallableRealization, ExternalPropertyRealization};
use crate::fx_hash::HashMap;
use crate::worker_cells::SharedCell;
use std::sync::{Arc, Mutex, Once, PoisonError, Weak};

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
/// which of them are friends. The friend flags are positional and match exactly what
/// `cp.grants_internal_access` selects, so a main and a test compile over the same jars differ.
type Registry = Vec<(Vec<EntryKey>, Vec<bool>, Arc<LibraryRecords>)>;

thread_local! {
    /// This thread's compositions. Only this thread reads them; the lock is for the process
    /// forgetting an entry, which reaches every thread's.
    static SHARED: Arc<Mutex<Registry>> = {
        let registry = Arc::new(Mutex::new(Vec::new()));
        static TRACKED: Once = Once::new();
        TRACKED.call_once(|| track(&EveryThreadsCompositions));
        EVERY_THREADS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::downgrade(&registry));
        registry
    };
}

/// The registry of each thread that has one, for as long as the thread lives.
static EVERY_THREADS: Mutex<Vec<Weak<Mutex<Registry>>>> = Mutex::new(Vec::new());

/// The registries are among the process's caches of what entries hold.
struct EveryThreadsCompositions;

impl Forgets for EveryThreadsCompositions {
    fn forget(&self, forgotten: &dyn Fn(&std::path::Path) -> bool) {
        let mut every = EVERY_THREADS.lock().unwrap_or_else(PoisonError::into_inner);
        every.retain(|registry| {
            let Some(registry) = registry.upgrade() else {
                // Its thread has ended.
                return false;
            };
            registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(key, _, _)| !key.names_entry(forgotten));
            true
        });
    }
}

/// The records of an archive-only composition, built once per thread and reused by every
/// `Classpath` over the same entries, stamps and friend entries. The worker threads of one
/// compilation share their classpath's set; the registry only decides which classpaths built on
/// this thread reuse one.
pub(super) fn shared(key: &[EntryKey], friends: &[bool]) -> Arc<LibraryRecords> {
    SHARED.with(|registry| {
        let mut registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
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
    fn a_forgotten_entry_takes_its_compositions_from_every_thread() {
        let dir = scratch("forgotten-records");
        let (jar, other) = (dir.join("lib.jar"), dir.join("other.jar"));
        std::fs::write(&jar, EMPTY_ZIP).unwrap();
        std::fs::write(&other, EMPTY_ZIP).unwrap();
        let (ask, asked) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel();
        let built = |path: &std::path::Path| Classpath::new(vec![path.to_path_buf()]).records();
        let (jar, other) = (&jar, &other);
        let kept = std::thread::scope(|scope| {
            // A thread that keeps its compositions while another thread forgets the entry.
            let keeper = scope.spawn(move || {
                let (of_jar, of_other) = (built(jar), built(other));
                answer.send(()).unwrap();
                asked.recv().unwrap();
                (
                    Arc::ptr_eq(&of_jar, &built(jar)),
                    Arc::ptr_eq(&of_other, &built(other)),
                )
            });
            answered.recv().unwrap();
            crate::jvm::classpath::forget_entries(std::slice::from_ref(jar));
            ask.send(()).unwrap();
            keeper.join().unwrap()
        });
        // The forgotten entry's records are built anew; the other entry's are the same.
        assert_eq!(kept, (false, true));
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
