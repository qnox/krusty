//! Rolling a class back to an earlier point of its writing: the constants and source-map lines of
//! code compiled only to be read back as a method node and written into another class.

use super::{ClassWriter, Const, ConstPool};
use crate::jvm::source_map::SourceMap;

/// A point in a class's writing that [`ClassWriter::rollback`] returns its pool and source map to.
pub struct ClassCheckpoint {
    entries: usize,
    slots: usize,
    members: [usize; 3],
    bootstrap_methods: usize,
    inner_class_candidates: usize,
    callee_signatures: usize,
    source_map: SourceMap,
    method_source_map: SourceMap,
}

impl ConstPool {
    /// Forget every entry interned past the first `entries` (whose slots start past `slots`).
    fn truncate(&mut self, entries: usize, slots: usize) {
        for forgotten in self.entries.drain(entries..) {
            if let Const::Utf8(text) = &forgotten {
                self.utf8_index.remove(text);
            } else {
                self.dedup.remove(&forgotten);
            }
        }
        self.slot_entries.truncate(slots);
    }
}

impl ClassWriter {
    /// What code compiled from here on may leave behind in the class, for [`Self::rollback`].
    pub fn checkpoint(&self) -> ClassCheckpoint {
        ClassCheckpoint {
            entries: self.cp.entries.len(),
            slots: self.cp.slot_entries.len(),
            members: self.member_counts(),
            bootstrap_methods: self.bootstrap_methods.len(),
            inner_class_candidates: self.inner_class_candidates.len(),
            callee_signatures: self.callee_signature_count(),
            source_map: self.source_map.clone(),
            method_source_map: self.method_source_map.clone(),
        }
    }

    /// Restore only the source-map state from `checkpoint`.
    ///
    /// A literal lambda is compiled into a scratch method before the enclosing inline body is
    /// written. Its constants and any members remain inputs to that later write, but source-map
    /// ranges must not become visible until the lambda is actually inserted into the body.
    pub fn restore_source_map(&mut self, checkpoint: &ClassCheckpoint) {
        self.source_map = checkpoint.source_map.clone();
        self.method_source_map = checkpoint.method_source_map.clone();
    }

    /// Forget what code compiled since `checkpoint` left in the class: its constants, source-map
    /// lines, bootstrap methods and nested-class candidates and inline callee signatures, all of which only that code referred
    /// to. It was compiled to be read back as a method node and written elsewhere, which kotlinc
    /// never writes into this class. Nothing is forgotten, and `false` returned, when that code
    /// also declared a member (a method or field) of the class, which the class would still carry.
    pub fn rollback(&mut self, checkpoint: ClassCheckpoint) -> bool {
        if self.member_counts() != checkpoint.members {
            return false;
        }
        self.cp.truncate(checkpoint.entries, checkpoint.slots);
        self.bootstrap_methods
            .truncate(checkpoint.bootstrap_methods);
        self.inner_class_candidates
            .truncate(checkpoint.inner_class_candidates);
        self.truncate_callee_signatures(checkpoint.callee_signatures);
        self.source_map = checkpoint.source_map;
        self.method_source_map = checkpoint.method_source_map;
        true
    }

    fn member_counts(&self) -> [usize; 3] {
        [
            self.fields.len(),
            self.late_fields.len(),
            self.methods.len(),
        ]
    }
}

#[test]
fn rollback_drops_the_utf8_index_entry() {
    let mut pool = super::ConstPool::default();
    let keep = pool.utf8("keep");
    let extra = pool.utf8("extra");
    assert_ne!(keep, extra);
    pool.truncate(1, 1);
    assert_eq!(pool.lookup_utf8("keep"), Some(keep));
    assert!(pool.lookup_utf8("extra").is_none());
    let again = pool.utf8("extra");
    assert_eq!(pool.lookup_utf8("extra"), Some(again));
    assert_eq!(pool.utf8_at(again), Some("extra"));
}

#[test]
fn rollback_forgets_the_inline_callee_signatures_scratch_code_recorded() {
    use super::{InnerClassSpec, ACC_FINAL, ACC_PUBLIC, ACC_STATIC};
    let candidate = InnerClassSpec {
        inner: "dep/Outer$Nested".to_string(),
        outer: Some("dep/Outer".to_string()),
        name: Some("Nested".to_string()),
        access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
    };
    let rows = |rolled_back: bool| {
        let mut writer = ClassWriter::new("Use", "java/lang/Object");
        writer.add_inner_class(candidate.clone());
        let checkpoint = writer.checkpoint();
        writer.map_inline_callee_signature("(Ldep/Outer$Nested;)V");
        if rolled_back {
            assert!(writer.rollback(checkpoint));
        }
        crate::jvm::classreader::parse_class(&writer.finish())
            .expect("parse class")
            .inner_classes
            .len()
    };
    assert_eq!(rows(false), 1);
    assert_eq!(rows(true), 0);
}
