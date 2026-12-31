//! Which member references and class constants the class's own code names, as opposed to code
//! copied from an inline function's compiled body.
//!
//! kotlinc lists a nested class in `InnerClasses` when its type mapper maps a signature or class
//! naming it while generating the class. The instructions its inliner copies from a compiled inline
//! function (`Continuation.resume`'s `Result.Companion` read, a `checkcast` to a nested class) never
//! pass through that mapper, and neither do the ones its coroutine transformer adds with raw ASM (a
//! spilled local's `checkcast` on restore), and neither does the operand of a written `is` or
//! `as`, so a nested class only such code names gets no row. A
//! reference interned while copying is recorded as copied; one the class's own code interns is
//! recorded as mapped.

use crate::fx_hash::HashSet;

use super::{ClassWriter, Const, ConstPool};

/// The member references interned while copying compiled code, and those interned otherwise.
#[derive(Default)]
pub(super) struct MappedMembers {
    copying: bool,
    copied: HashSet<u16>,
    mapped: HashSet<u16>,
    /// Class constants copying created; one that existed before (the class's own name, its
    /// supertypes) was not created by the copy.
    copied_classes: HashSet<u16>,
    mapped_classes: HashSet<u16>,
    /// Descriptors of the locals the class's own code declares. kotlinc maps a local's type when
    /// it declares the variable; a local the inliner copies keeps the callee's descriptor.
    local_types: crate::fx_hash::HashSet<String>,
    /// Signatures of the inline functions whose bodies the class's own code splices, in order, so
    /// a rollback of scratch code forgets the ones it recorded.
    callee_signatures: Vec<String>,
    /// The descriptors of the member references the class's own code interned, in order, so a
    /// rollback of scratch code keeps the nested classes they name.
    mapped_descriptors: Vec<String>,
    /// Call-site descriptors for `InnerClasses` mention retention on specific member references
    /// where erased type-parameter positions are replaced by `Ljava/lang/Object;` instead of their
    /// declared upper bounds.
    member_inner_descriptors: crate::fx_hash::HashMap<u16, Vec<String>>,
    /// Member references recorded WITHOUT a custom `InnerClasses` descriptor override.
    raw_inner_members: HashSet<u16>,
    /// Monotonic generation bumped on raw/override mutations or rollback so mention caches
    /// never reuse stale class sets.
    inner_descriptor_generation: usize,
}

pub(super) struct InnerDescriptorCheckpoint {
    member_inner_descriptors: crate::fx_hash::HashMap<u16, Vec<String>>,
    raw_inner_members: HashSet<u16>,
}

impl MappedMembers {
    fn record(&mut self, index: u16) -> u16 {
        if self.copying {
            self.copied.insert(index);
        } else {
            self.mapped.insert(index);
        }
        index
    }

    /// How many references and local types the class's own code names; the mention cache is
    /// rebuilt when it grows.
    pub(super) fn mapped_count(&self) -> usize {
        self.mapped.len()
            + self.local_types.len()
            + self.callee_signatures.len()
            + self.inner_descriptor_generation
    }

    /// The `InnerClasses` descriptors recorded for `index`, when every non-copied reference to
    /// `index` carries explicit type-parameter-erased descriptors.
    pub(super) fn inner_descriptors(&self, index: u16) -> Option<&[String]> {
        (!self.raw_inner_members.contains(&index))
            .then(|| self.member_inner_descriptors.get(&index).map(Vec::as_slice))
            .flatten()
    }

    /// All custom `InnerClasses` descriptors active across non-copied member references whose
    /// `NameAndType` was overridden.
    pub(super) fn active_inner_descriptors(&self) -> impl Iterator<Item = &str> {
        self.member_inner_descriptors
            .iter()
            .filter(|(&index, _)| {
                !self.raw_inner_members.contains(&index) && !self.copied_only(index)
            })
            .flat_map(|(_, descs)| descs.iter().map(String::as_str))
    }

    /// The descriptors the class's own code names for `InnerClasses`: the local variable
    /// descriptors it declares, then the inline callee signatures it maps.
    pub(super) fn local_types(&self) -> impl Iterator<Item = &str> {
        self.local_types
            .iter()
            .chain(&self.callee_signatures)
            .map(String::as_str)
    }

    /// Whether only copied code names the member reference at `index`.
    pub(super) fn copied_only(&self, index: u16) -> bool {
        self.copied.contains(&index) && !self.mapped.contains(&index)
    }

    /// Whether only copied code names the class constant at `index`.
    pub(super) fn copied_only_class(&self, index: u16) -> bool {
        self.copied_classes.contains(&index) && !self.mapped_classes.contains(&index)
    }
}

impl ClassWriter {
    /// Add an implemented interface / extended interface by internal name.
    pub fn add_interface(&mut self, internal: &str) {
        let c = self.class_ref(internal);
        self.interfaces.push(c);
    }

    /// Add an implemented interface without mapping it through the type mapper (such as kotlinc's
    /// synthetic collection/suspend marker interfaces), so it contributes no `InnerClasses` row
    /// unless mapped elsewhere by the class.
    pub fn add_unmapped_interface(&mut self, internal: &str) {
        let c = self.copying(|writer| writer.class_ref(internal));
        self.interfaces.push(c);
    }

    /// Constant-pool index of a `Class` entry, for `new`, `checkcast` and the like.
    pub fn class_ref(&mut self, internal: &str) -> u16 {
        self.with_class_origin(internal, |pool| pool.class(internal))
    }

    /// The class constant a written type operator checks against: the `instanceof` of `x is T`
    /// or the `checkcast` of `x as T`. kotlinc boxes that operand's type without its type mapper,
    /// so a nested class only such an operator names gets no `InnerClasses` row; any other use,
    /// a compiler-inserted cast included, still maps it.
    pub fn type_operand_class_ref(&mut self, internal: &str) -> u16 {
        self.copying(|writer| writer.class_ref(internal))
    }

    /// Record the signature of an inline function whose body the class copies. kotlinc maps the
    /// callee's own signature to emit the inline call, so the nested classes its parameter and
    /// return types name get `InnerClasses` rows even though no `invoke*` names the descriptor.
    pub fn map_inline_callee_signature(&mut self, descriptor: &str) {
        self.members.callee_signatures.push(descriptor.to_string());
    }

    /// How many member descriptors the class's own code has mapped, for a checkpoint.
    pub(super) fn mapped_descriptor_count(&self) -> usize {
        self.members.mapped_descriptors.len()
    }

    /// Map again, as inline callee signatures, the member descriptors the class's own code
    /// mapped past the first `count`.
    pub(super) fn keep_mapped_descriptors_since(&mut self, count: usize) {
        let kept = self.members.mapped_descriptors.split_off(count);
        for descriptor in kept {
            self.members.callee_signatures.push(descriptor);
        }
    }

    /// How many inline callee signatures the class has recorded, for a checkpoint.
    pub(super) fn callee_signature_count(&self) -> usize {
        self.members.callee_signatures.len()
    }

    /// Forget the inline callee signatures recorded past the first `count`.
    pub(super) fn truncate_callee_signatures(&mut self, count: usize) {
        self.members.callee_signatures.truncate(count);
    }

    /// Declare a local of `descriptor`: kotlinc's type mapper maps it unless the declaration is
    /// copied from an inline function's compiled body.
    pub fn declare_local_type(&mut self, descriptor: &str) {
        if !self.members.copying {
            self.members.local_types.insert(descriptor.to_string());
        }
    }

    /// The class constants the class's own code maps, which nothing else only copied.
    pub(super) fn mapped_class_names(&self) -> Vec<String> {
        self.cp
            .class_names()
            .into_iter()
            .filter(|name| self.names_class(name))
            .collect()
    }

    /// Declare an inlined lambda's parameter of `descriptor`. The lambda's body is the caller's own
    /// code even where the parameter is bound beside instructions copied from the inline function,
    /// so kotlinc's type mapper maps the parameter's type whether or not the binding is a copy.
    pub fn declare_inline_lambda_parameter_type(&mut self, descriptor: &str) {
        self.members.local_types.insert(descriptor.to_string());
    }

    /// Whether the class's own code, or a declaration, names `internal` as a class constant.
    pub(super) fn names_class(&self, internal: &str) -> bool {
        self.cp
            .class_index(internal)
            .is_some_and(|index| !self.members.copied_only_class(index))
    }

    pub fn methodref(&mut self, class: &str, name: &str, desc: &str) -> u16 {
        if !self.members.copying {
            self.members.mapped_descriptors.push(desc.to_string());
        }
        let index = self.with_class_origin(class, |pool| pool.methodref(class, name, desc));
        self.members.record(index)
    }

    pub fn interface_methodref(&mut self, class: &str, name: &str, desc: &str) -> u16 {
        if !self.members.copying {
            self.members.mapped_descriptors.push(desc.to_string());
        }
        let index =
            self.with_class_origin(class, |pool| pool.interface_methodref(class, name, desc));
        self.members.record(index)
    }

    pub fn fieldref(&mut self, class: &str, name: &str, desc: &str) -> u16 {
        if !self.members.copying {
            self.members.mapped_descriptors.push(desc.to_string());
        }
        let index = self.with_class_origin(class, |pool| pool.fieldref(class, name, desc));
        self.members.record(index)
    }

    /// Run `intern`, which interns `class`'s `CONSTANT_Class` (itself or as a member's owner), and
    /// record that class constant's origin: the class's own code maps it, while copied code
    /// creates it only if no entry existed before.
    fn with_class_origin(
        &mut self,
        class: &str,
        intern: impl FnOnce(&mut ConstPool) -> u16,
    ) -> u16 {
        // The pool interns the physical classfile name (`kotlin/Double$Companion` is
        // `kotlin/jvm/internal/DoubleCompanionObject`), so the origin is that entry's.
        let physical = crate::jvm::names::classfile_internal_name(class);
        let created = !self.cp.has_class(&physical);
        let index = intern(&mut self.cp);
        let class = self
            .cp
            .class_index(&physical)
            .expect("interning a class constant or a member of the class adds its class entry");
        if !self.members.copying {
            self.members.mapped_classes.insert(class);
        } else if created {
            self.members.copied_classes.insert(class);
        }
        index
    }

    /// Record that the class's own code names `internal`: a reified type argument kotlinc's
    /// inliner writes into the copied body through the call site's type mapper, so the class
    /// constant it created is the caller's own and `InnerClasses` lists a nested class. A class the
    /// copied body never named stays out of the pool.
    pub fn claim_reified_class(&mut self, internal: &str) {
        let physical = crate::jvm::names::classfile_internal_name(internal);
        if let Some(class) = self.cp.class_index(&physical) {
            self.members.mapped_classes.insert(class);
        }
    }

    /// Run `copy`, which writes instructions copied from a compiled inline function's body, with
    /// every member reference it interns recorded as copied.
    pub fn copying<T>(&mut self, copy: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.set_copying(true);
        let result = copy(self);
        self.set_copying(outer);
        result
    }

    /// Record the member references interned from now on as copied (`true`) or as the class's own
    /// (`false`); returns the previous setting so the caller can restore it.
    pub fn set_copying(&mut self, copying: bool) -> bool {
        std::mem::replace(&mut self.members.copying, copying)
    }

    /// Record a callee descriptor for `InnerClasses` retention on member reference `member` (with
    /// erased type-parameter upper bounds replaced by `Ljava/lang/Object;`). No-op while copying
    /// compiled inline instructions.
    pub fn record_callee_inner_descriptor(&mut self, member: u16, descriptor: &str) {
        if self.members.copying {
            return;
        }
        let entries = self
            .members
            .member_inner_descriptors
            .entry(member)
            .or_default();
        if !entries.iter().any(|existing| existing == descriptor) {
            entries.push(descriptor.to_string());
            self.members.inner_descriptor_generation += 1;
        }
    }

    /// Record that `member` was invoked by the class's own code without a type-parameter inner
    /// descriptor override, keeping its raw descriptor active for `InnerClasses` retention even if
    /// another site also invoked it with an override.
    pub fn mark_member_raw_inner_descriptor(&mut self, member: u16) {
        if !self.members.copying && self.members.raw_inner_members.insert(member) {
            self.members.inner_descriptor_generation += 1;
        }
    }

    pub(super) fn snapshot_inner_descriptors(&self) -> InnerDescriptorCheckpoint {
        InnerDescriptorCheckpoint {
            member_inner_descriptors: self.members.member_inner_descriptors.clone(),
            raw_inner_members: self.members.raw_inner_members.clone(),
        }
    }

    pub(super) fn restore_inner_descriptors(&mut self, snapshot: InnerDescriptorCheckpoint) {
        self.members.member_inner_descriptors = snapshot.member_inner_descriptors;
        self.members.raw_inner_members = snapshot.raw_inner_members;
        self.members.inner_descriptor_generation += 1;
    }

    /// Record the class constants `created` names, which no instruction of the class's own code
    /// interned, as not named by that code.
    pub(super) fn record_unmapped_classes(&mut self, created: &[String]) {
        for name in created {
            if let Some(index) = self.cp.class_index(name) {
                self.members.copied_classes.insert(index);
            }
        }
    }

    /// The `NameAndType` entries only copied member references (or members with overridden
    /// `InnerClasses` descriptors) use: their raw descriptors must not introduce extra rows.
    pub(super) fn copied_only_name_and_types(&self) -> HashSet<u16> {
        let mut skipped = HashSet::default();
        let mut used = HashSet::default();
        for slot in 1..=self.cp.slot_entries.len() {
            let index = u16::try_from(slot).expect("a constant pool index fits in u16");
            let Some(
                Const::Methodref(_, name_and_type)
                | Const::InterfaceMethodref(_, name_and_type)
                | Const::Fieldref(_, name_and_type),
            ) = self.cp.entry_at(index)
            else {
                continue;
            };
            if self.members.copied_only(index) || self.members.inner_descriptors(index).is_some() {
                skipped.insert(*name_and_type);
            } else {
                used.insert(*name_and_type);
            }
        }
        skipped.retain(|name_and_type| !used.contains(name_and_type));
        skipped
    }
}

#[cfg(test)]
mod tests {
    use super::ClassWriter;

    /// A reference only copied code interns is copied; the class's own use of the same reference,
    /// before or after the copy, makes it mapped, and so does its descriptor's `NameAndType`.
    #[test]
    fn a_reference_is_copied_only_until_the_class_names_it_itself() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let copied = writer.copying(|writer| writer.fieldref("H", "item", "LH$Item;"));
        let shared = writer.copying(|writer| writer.methodref("H", "make", "()LH$Item;"));
        assert!(writer.members.copied_only(copied));
        assert!(writer.members.copied_only(shared));
        assert_eq!(writer.copied_only_name_and_types().len(), 2);

        assert_eq!(writer.methodref("H", "make", "()LH$Item;"), shared);
        assert!(writer.members.copied_only(copied));
        assert!(!writer.members.copied_only(shared));
        assert_eq!(writer.copied_only_name_and_types().len(), 1);
    }

    /// A class constant copied code creates is not named by the class until its own code interns
    /// it; one that existed before the copy, such as a supertype, stays named.
    #[test]
    fn a_class_constant_is_copied_only_when_the_copy_created_it() {
        let mut writer = ClassWriter::new("T", "S$Base");
        writer.copying(|writer| {
            writer.class_ref("H$Item");
            writer.class_ref("S$Base");
        });
        assert!(!writer.names_class("H$Item"));
        assert!(writer.names_class("S$Base"));

        writer.class_ref("H$Item");
        assert!(writer.names_class("H$Item"));
    }

    /// A member reference interns its owner's class constant, so a copied call on a nested owner
    /// names no class until the class's own code references that owner, through a member or not.
    #[test]
    fn a_copied_member_reference_creates_its_owner_as_copied() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        writer.copying(|writer| {
            writer.methodref("H$Item", "touch", "()V");
            writer.interface_methodref("H$Shape", "area", "()I");
            writer.fieldref("H$Slot", "value", "I");
            writer.class_ref("H$Item");
        });
        for owner in ["H$Item", "H$Shape", "H$Slot"] {
            assert!(!writer.names_class(owner), "{owner}");
        }

        writer.fieldref("H$Item", "size", "I");
        writer.class_ref("H$Shape");
        assert!(writer.names_class("H$Item"));
        assert!(writer.names_class("H$Shape"));
        assert!(!writer.names_class("H$Slot"));
    }
}
