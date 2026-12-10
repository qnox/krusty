//! The memberships of an emitted class in selected external KLIB interfaces, recorded through the
//! nominal descriptors of `nominal_descriptors`.

use super::*;

impl FileLowering<'_> {
    /// Non-numbered dependency interfaces do not appear in `model.implemented`. Retain their
    /// nominal identities alongside that existing numbered closure and the built-in markers.
    /// A class below a library superclass (a coroutine frame below the library's continuation
    /// implementation) is an instance of the interfaces that superclass's published supertypes
    /// reach, too.
    pub(super) fn dependency_interface_memberships(
        &mut self,
        class: ClassId,
        local_interfaces: &[ClassId],
    ) -> Result<Vec<DataId>, Unsupported> {
        let declared = &self.ir.classes[class as usize];
        // A library superclass's interfaces are the ones its KLIB declares or the runtime marks. A
        // builtin supertype no KLIB declares (`java.io.Serializable` of a builtin `Enum`, when the
        // program is compiled against no library) names nothing of this target's type system.
        let inherited = self
            .classifiers
            .inherited_interfaces(declared.fq_name_id())
            .into_iter()
            .filter(|name| {
                super::classifier_shapes::standard_interface_descriptor(*name).is_some()
                    || self.classifiers.classifier(*name).is_some_and(|fact| {
                        fact.klib_identity.is_some()
                            || super::classifier_shapes::has_runtime_representation(
                                self.classifiers,
                                *name,
                            )
                    })
            })
            .collect::<Vec<_>>();
        let pending = declared
            .interfaces
            .iter()
            .chain(
                local_interfaces
                    .iter()
                    .flat_map(|interface| self.ir.classes[*interface as usize].interfaces.iter()),
            )
            .chain(inherited)
            .filter(|name| self.ir.class_id_by_name(*name).is_none())
            .collect::<Vec<_>>();
        self.dependency_interface_closure(pending)
    }

    /// The runtime descriptors of the dependency interfaces `pending` names and of every interface
    /// they extend: what an instance of all of them is a member of.
    pub(super) fn dependency_interface_closure(
        &mut self,
        mut pending: Vec<krusty::types::TypeName>,
    ) -> Result<Vec<DataId>, Unsupported> {
        let mut visited = krusty::fx_hash::HashSet::default();
        let mut descriptors = Vec::new();
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            let fact = self
                .classifiers
                .classifier(name)
                .ok_or("an implemented dependency interface without frozen classifier facts")?;
            if !fact.is_interface() {
                return Err("an implemented dependency interface with a non-interface kind".into());
            }
            // Function and mapped-collection roles retain their existing semantic/physical
            // markers below; nominal descriptors must not replace that representation contract.
            if !super::classifier_shapes::has_runtime_representation(self.classifiers, name) {
                let descriptor = self
                    .type_descriptor(Ty::obj_name(name))?
                    .ok_or("an implemented dependency interface without a runtime descriptor")?;
                if !descriptors.contains(&descriptor) {
                    descriptors.push(descriptor);
                }
            }
            for parent in fact.supertypes.iter().copied() {
                // Interfaces' ordinary Any supertype is not an interface membership.
                let parent_fact = self
                    .classifiers
                    .classifier(parent)
                    .ok_or("a dependency interface supertype without frozen classifier facts")?;
                if parent_fact.is_interface() {
                    pending.push(parent);
                }
            }
        }
        Ok(descriptors)
    }
}
