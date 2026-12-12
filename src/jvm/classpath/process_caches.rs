//! The process-wide caches of what classpath entries hold, and how a process gives them back.
//!
//! A cache here outlives the compilation that filled it: the next compilation over the same jar,
//! directory or JDK image finds the entry read. That is right for as long as another compilation
//! will read the entry, and it is the owner of the process who knows that: a build tool knows
//! which of its modules are still to compile, a test harness reuses the same libraries
//! throughout. So nothing here is dropped behind a caller's back; [`forget_entries`] drops what
//! every cache holds for the entries the caller names.
//!
//! Each cache registers itself when it is first used ([`track`], [`tracked`]). A cache is found
//! by its key, which names the entry, or the entries of the composition, its values were read
//! from ([`NamesEntries`]).

use super::EntryKey;
use crate::fx_hash::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

/// A cache key that names the classpath entries its value was read from.
pub(in crate::jvm) trait NamesEntries {
    /// Whether one of those entries is at a path `forgotten` accepts.
    fn names_entry(&self, forgotten: &dyn Fn(&Path) -> bool) -> bool;
}

impl NamesEntries for EntryKey {
    fn names_entry(&self, forgotten: &dyn Fn(&Path) -> bool) -> bool {
        forgotten(&self.path)
    }
}

impl NamesEntries for PathBuf {
    fn names_entry(&self, forgotten: &dyn Fn(&Path) -> bool) -> bool {
        forgotten(self)
    }
}

impl<K: NamesEntries> NamesEntries for Vec<K> {
    fn names_entry(&self, forgotten: &dyn Fn(&Path) -> bool) -> bool {
        self.iter().any(|key| key.names_entry(forgotten))
    }
}

/// An entry with something that tells its values apart: a package, a position in a classpath.
impl<K: NamesEntries, D> NamesEntries for (K, D) {
    fn names_entry(&self, forgotten: &dyn Fn(&Path) -> bool) -> bool {
        self.0.names_entry(forgotten)
    }
}

/// A process-wide cache that can drop what it holds for some entries.
pub(in crate::jvm) trait Forgets: Sync {
    fn forget(&self, forgotten: &dyn Fn(&Path) -> bool);
}

impl<K: NamesEntries + Send, V: Send, S: Send> Forgets
    for OnceLock<Mutex<std::collections::HashMap<K, V, S>>>
{
    fn forget(&self, forgotten: &dyn Fn(&Path) -> bool) {
        if let Some(cache) = self.get() {
            cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|key, _| !key.names_entry(forgotten));
        }
    }
}

impl<K, V> Forgets for OnceLock<Mutex<crate::lru::LruCache<K, V>>>
where
    K: NamesEntries + Eq + std::hash::Hash + Clone + Send,
    V: Send,
{
    fn forget(&self, forgotten: &dyn Fn(&Path) -> bool) {
        if let Some(cache) = self.get() {
            cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|key| !key.names_entry(forgotten));
        }
    }
}

impl<T: Send + Sync> Forgets for OnceLock<EntryCache<T>> {
    fn forget(&self, forgotten: &dyn Fn(&Path) -> bool) {
        if let Some(cache) = self.get() {
            cache
                .map
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|key, _| !key.names_entry(forgotten));
        }
    }
}

fn tracked_caches() -> &'static Mutex<Vec<&'static dyn Forgets>> {
    static TRACKED: Mutex<Vec<&'static dyn Forgets>> = Mutex::new(Vec::new());
    &TRACKED
}

/// Make `cache` one of the caches [`forget_entries`] reaches. A cache calls this once, from the
/// initializer of its own static.
pub(in crate::jvm) fn track(cache: &'static dyn Forgets) {
    tracked_caches()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(cache);
}

/// A new per-entry cache for the static `cache`, tracked.
pub(super) fn tracked<T: Send + Sync>(cache: &'static OnceLock<EntryCache<T>>) -> EntryCache<T> {
    track(cache);
    EntryCache::new()
}

/// Drop what every process-wide cache holds for the classpath entries at `paths`: what was read
/// from each, and what was composed for a classpath that lists one of them. A compilation
/// running now keeps what it already holds, and an entry forgotten too early is read again by
/// the next compilation that lists it.
pub fn forget_entries(paths: &[PathBuf]) {
    let forgotten = |path: &Path| paths.iter().any(|forgotten| forgotten == path);
    let caches = tracked_caches()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for cache in caches {
        cache.forget(&forgotten);
    }
}

/// A process-global cache of a value derived from a SINGLE classpath entry (jar / dir / jimage), keyed
/// by that entry's path. A jar's classes, extension statics, and type aliases are identical wherever the
/// jar appears, so its contribution is built ONCE and shared by every classpath that includes it — a
/// classpath that only adds one library reuses every other entry's cached contribution and builds just
/// the new one. This is the composable layer UNDER the whole-classpath indexes: compose an index per cp
/// from these per-entry parts instead of rescanning every jar when the cp differs by a single entry.
pub(super) struct EntryCache<T> {
    pub(super) map: RwLock<HashMap<EntryKey, Arc<T>>>,
}

impl<T> EntryCache<T> {
    pub(super) fn new() -> Self {
        EntryCache {
            map: RwLock::new(HashMap::default()),
        }
    }
    /// The entry's cached value, built once via `build` on first request. The map lock is held across
    /// the build so worker threads starting together build each entry exactly once, not N times (this
    /// subsumes the ad-hoc per-index build locks).
    pub(super) fn get_or_build(&self, key: &EntryKey, build: impl FnOnce() -> T) -> Arc<T> {
        self.get_or_build_if(key, build, |_| true)
    }

    pub(super) fn get_or_build_if(
        &self,
        key: &EntryKey,
        build: impl FnOnce() -> T,
        cacheable: impl FnOnce(&T) -> bool,
    ) -> Arc<T> {
        if let Some(v) = self.map.read().unwrap().get(key).cloned() {
            return v;
        }
        // Recheck after acquiring the exclusive build lock: another worker may have completed the
        // same cold entry between our read miss and this write acquisition.
        let mut map = self.map.write().unwrap();
        if let Some(v) = map.get(key).cloned() {
            return v;
        }
        let v = Arc::new(build());
        if cacheable(&v) {
            map.insert(key.clone(), v.clone());
        }
        v
    }

    /// Build transactionally: failures are returned and never published as a partial entry value.
    pub(super) fn get_or_try_build<E>(
        &self,
        key: &EntryKey,
        build: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        if let Some(value) = self.map.read().unwrap().get(key).cloned() {
            return Ok(value);
        }
        let mut map = self.map.write().unwrap();
        if let Some(value) = map.get(key).cloned() {
            return Ok(value);
        }
        let value = Arc::new(build()?);
        map.insert(key.clone(), value.clone());
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Classpath;
    use super::*;

    const EMPTY_ZIP: &[u8] = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

    fn key(path: &str) -> EntryKey {
        EntryKey {
            path: PathBuf::from(path),
            stamp: None,
            jdk_release: None,
        }
    }

    fn only(path: &'static str) -> impl Fn(&Path) -> bool {
        move |candidate| candidate == Path::new(path)
    }

    #[test]
    fn a_key_names_the_entries_its_value_was_read_from() {
        assert!(key("/a.jar").names_entry(&only("/a.jar")));
        assert!(!key("/a.jar").names_entry(&only("/b.jar")));
        let composition = vec![key("/a.jar"), key("/b.jar")];
        assert!(composition.names_entry(&only("/b.jar")));
        assert!(!composition.names_entry(&only("/c.jar")));
        assert!((key("/a.jar"), 7).names_entry(&only("/a.jar")));
        assert!(vec![(key("/a.jar"), 0), (key("/b.jar"), 1)].names_entry(&only("/b.jar")));
        assert!(PathBuf::from("/a.klib").names_entry(&only("/a.klib")));
    }

    #[test]
    fn a_forgotten_entry_is_built_again_and_the_others_are_kept() {
        static CACHE: OnceLock<EntryCache<u32>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| tracked(&CACHE));
        // Paths of this test's own, so that the caches other tests fill are left alone.
        let (kept, forgotten) = (
            "/process-caches-test/kept.jar",
            "/process-caches-test/forgotten.jar",
        );
        assert_eq!(*cache.get_or_build(&key(kept), || 1), 1);
        assert_eq!(*cache.get_or_build(&key(forgotten), || 2), 2);
        assert_eq!(*cache.get_or_build(&key(forgotten), || 3), 2);
        forget_entries(&[PathBuf::from(forgotten)]);
        assert_eq!(*cache.get_or_build(&key(forgotten), || 4), 4);
        assert_eq!(*cache.get_or_build(&key(kept), || 5), 1);
    }

    #[test]
    fn a_map_keyed_by_a_composition_forgets_every_composition_listing_the_entry() {
        static CACHE: OnceLock<Mutex<HashMap<Vec<EntryKey>, u32>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| {
            track(&CACHE);
            Mutex::new(HashMap::default())
        });
        let (shared, gone) = (
            key("/process-caches-test/shared.jar"),
            key("/process-caches-test/gone.jar"),
        );
        cache.lock().unwrap().extend([
            (vec![shared.clone()], 1),
            (vec![shared.clone(), gone.clone()], 2),
            (vec![gone.clone()], 3),
        ]);
        forget_entries(std::slice::from_ref(&gone.path));
        let left: Vec<u32> = cache.lock().unwrap().values().copied().collect();
        assert_eq!(left, [1]);
    }

    #[test]
    fn a_classpath_over_a_forgotten_library_reads_it_again() {
        let directory = std::env::temp_dir().join(format!("krusty-forget-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let (forgotten, kept) = (directory.join("forgotten.jar"), directory.join("kept.jar"));
        std::fs::write(&forgotten, EMPTY_ZIP).unwrap();
        std::fs::write(&kept, EMPTY_ZIP).unwrap();
        let before = Classpath::new(vec![forgotten.clone()]);
        let kept_before = Classpath::new(vec![kept.clone()]);
        assert!(Arc::ptr_eq(
            &before.records(),
            &Classpath::new(vec![forgotten.clone()]).records()
        ));
        forget_entries(std::slice::from_ref(&forgotten));
        // The compilation that holds the records keeps them; the next one starts afresh.
        let after = Classpath::new(vec![forgotten.clone()]);
        assert!(!Arc::ptr_eq(&before.records(), &after.records()));
        assert!(Arc::ptr_eq(
            &after.records(),
            &Classpath::new(vec![forgotten]).records()
        ));
        assert!(Arc::ptr_eq(
            &kept_before.records(),
            &Classpath::new(vec![kept]).records()
        ));
        std::fs::remove_dir_all(directory).ok();
    }
}
