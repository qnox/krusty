//! One qualified path of a public signature, hashed once.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::fx_hash::FxHasher;

/// One exact qualified path in a public KLIB signature.
///
/// A signature is the key of the tables every body links through, so its paths are hashed and
/// compared far more often than they are built. Each path hashes its segments when it is built,
/// and every later hash, and every comparison of unequal paths, reads that one word.
#[derive(Clone)]
pub struct KlibNamePath {
    /// The hash of `segments`, which never change.
    hash: u64,
    /// Shared, so the many references a body makes to one declaration do not each copy its path.
    segments: Arc<[String]>,
}

impl KlibNamePath {
    pub(super) fn new(segments: impl Into<Arc<[String]>>) -> Self {
        let segments = segments.into();
        let mut hasher = FxHasher::default();
        segments.hash(&mut hasher);
        Self {
            hash: hasher.finish(),
            segments,
        }
    }

    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Whether both paths are one stored list, which is what makes a clone of a signature cheap.
    #[cfg(test)]
    pub(crate) fn shares_segments_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.segments, &other.segments)
    }
}

impl PartialEq for KlibNamePath {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.segments == other.segments
    }
}

impl Eq for KlibNamePath {}

impl Hash for KlibNamePath {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// Paths order by their segments alone.
impl Ord for KlibNamePath {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.segments.cmp(&other.segments)
    }
}

impl PartialOrd for KlibNamePath {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Debug for KlibNamePath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("KlibNamePath")
            .field("segments", &self.segments)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a path feeds a hasher.
    #[derive(Default)]
    struct Written(Vec<u8>);

    impl Hasher for Written {
        fn finish(&self) -> u64 {
            0
        }

        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    fn path(segments: &[&str]) -> KlibNamePath {
        KlibNamePath::new(
            segments
                .iter()
                .map(|segment| (*segment).to_owned())
                .collect::<Vec<_>>(),
        )
    }

    fn written(path: &KlibNamePath) -> Vec<u8> {
        let mut written = Written::default();
        path.hash(&mut written);
        written.0
    }

    #[test]
    fn a_path_hashes_one_word_however_long_it_is() {
        let long = path(&["kotlin", "collections", "AbstractMutableList"]);
        assert_eq!(written(&long).len(), std::mem::size_of::<u64>());
        assert_eq!(written(&path(&[])).len(), std::mem::size_of::<u64>());
    }

    #[test]
    fn paths_built_apart_are_equal_and_hash_alike() {
        let first = path(&["kotlin", "collections"]);
        let second = path(&["kotlin", "collections"]);
        assert!(!first.shares_segments_with(&second));
        assert_eq!(first, second);
        assert_eq!(written(&first), written(&second));
        // The same characters split differently name another path.
        assert_ne!(first, path(&["kotlin.collections"]));
        assert_ne!(path(&["ab", "c"]), path(&["a", "bc"]));
    }

    #[test]
    fn paths_order_and_print_by_their_segments() {
        assert!(path(&["a", "z"]) < path(&["b"]));
        assert!(path(&["a"]) < path(&["a", "a"]));
        assert_eq!(
            format!("{:?}", path(&["fixture"])),
            r#"KlibNamePath { segments: ["fixture"] }"#
        );
    }
}
