//! Rolling a class back to an earlier point of its writing: the constants and source-map lines of
//! code compiled only to be read back as a method node and written into another class.

use crate::fx_hash::HashSet;

use super::member_mapping::InnerDescriptorCheckpoint;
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
    mapped_descriptors: usize,
    inner_descriptors: InnerDescriptorCheckpoint,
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
            mapped_descriptors: self.mapped_descriptor_count(),
            inner_descriptors: self.snapshot_inner_descriptors(),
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
    /// lines, bootstrap methods, nested-class candidates and inline callee signatures, all of which
    /// only that code referred to. It was compiled to be read back as a method node and written elsewhere, which kotlinc
    /// never writes into this class. Nothing is forgotten, and `false` returned, when that code
    /// also declared a member (a method or field) of the class, which the class would still carry.
    pub fn rollback(&mut self, checkpoint: ClassCheckpoint) -> bool {
        if self.member_counts() != checkpoint.members {
            return false;
        }
        // The class's own code mapped each class constant it created; kotlinc keeps the nested
        // classes among them in `InnerClasses` whatever becomes of the code.
        let mapped = self.mapped_class_names();
        self.cp.truncate(checkpoint.entries, checkpoint.slots);
        self.bootstrap_methods
            .truncate(checkpoint.bootstrap_methods);
        self.inner_class_candidates
            .truncate(checkpoint.inner_class_candidates);
        self.truncate_callee_signatures(checkpoint.callee_signatures);
        self.keep_mapped_descriptors_since(checkpoint.mapped_descriptors);
        let remaining: HashSet<String> = self.cp.class_names().into_iter().collect();
        for class in mapped
            .into_iter()
            .filter(|class| !remaining.contains(class))
        {
            self.map_inline_callee_signature(&format!("L{class};"));
        }
        self.restore_inner_descriptors(checkpoint.inner_descriptors);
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

#[test]
fn rollback_forgets_callee_inner_descriptors_and_raw_member_marks() {
    use super::{InnerClassSpec, ACC_FINAL, ACC_PUBLIC, ACC_STATIC};
    let pre_only = InnerClassSpec {
        inner: "dep/Ctx$PreOnly".to_string(),
        outer: Some("dep/Ctx".to_string()),
        name: Some("PreOnly".to_string()),
        access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
    };
    let reused_only = InnerClassSpec {
        inner: "dep/Ctx$Reused".to_string(),
        outer: Some("dep/Ctx".to_string()),
        name: Some("Reused".to_string()),
        access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
    };
    let mut writer = ClassWriter::new("Use", "java/lang/Object");
    writer.add_inner_class(pre_only);
    writer.add_inner_class(reused_only);
    let pre = writer.interface_methodref("dep/Ctx", "pre", "(Ldep/Ctx$PreOnly;)V");

    let checkpoint = writer.checkpoint();
    // Mark the pre-checkpoint member as raw and intern a transient slot with an override during
    // scratch emission, then roll both back.
    writer.mark_member_raw_inner_descriptor(pre);
    let scratch = writer.interface_methodref("dep/Ctx", "scratch", "(Ldep/Ctx$Reused;)V");
    writer.record_callee_inner_descriptor(scratch, "(Ljava/lang/Object;)V");
    assert!(writer.rollback(checkpoint));

    // Reusing `scratch`'s CP slot without an override must use its raw descriptor (`dep/Ctx$Reused`)
    // instead of inheriting the rolled-back override, and `pre` must accept its override
    // (`dep/Ctx$PreOnly` stays omitted) because the rolled-back raw mark was forgotten.
    let reused = writer.interface_methodref("dep/Ctx", "scratch", "(Ldep/Ctx$Reused;)V");
    assert_eq!(reused, scratch);
    writer.record_callee_inner_descriptor(pre, "(Ljava/lang/Object;)V");
    let mut code = super::CodeBuilder::new(0);
    code.aconst_null();
    code.aconst_null();
    code.invokeinterface(pre, 1, 1);
    code.ret_void();
    writer.add_method(ACC_PUBLIC | ACC_STATIC, "use", "()V", &code);

    let parsed = crate::jvm::classreader::parse_class(&writer.finish()).expect("parse class");
    let inner_names: Vec<&str> = parsed
        .inner_classes
        .iter()
        .map(|row| row.inner.as_str())
        .collect();
    assert_eq!(inner_names, vec!["dep/Ctx$Reused"]);
}
