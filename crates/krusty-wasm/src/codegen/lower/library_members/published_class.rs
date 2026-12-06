//! Physical dispatch through a class already emitted by a dependency module.

use krusty::backend::{
    published_dependency_member_frame, BackendCallableFact, BackendClassifierSource,
    PublishedDependencyMemberFrame,
};
use krusty::ir::{Callee, ExprId, IrFile};
use krusty::libraries::{ExternalCallableKind, MemberRealization};

use super::super::super::super::encode::{Module, ValType};
use super::super::super::super::objects::REFERENCE;
use super::super::super::laid_out_classes::LaidOutClasses;
use super::super::{carrier, Unsupported};
use super::{library_member_identity, library_member_owner, MemberRole};

pub(in crate::codegen) struct PublishedMember {
    pub(in crate::codegen) table: u32,
    pub(in crate::codegen) slot: u32,
    pub(in crate::codegen) signature: u32,
    pub(in crate::codegen) frame: PublishedDependencyMemberFrame,
}

/// The same selected declaration controls both dependency prewalking and body emission.
/// No executable export is required for an abstract declaration's physical table slot.
pub(in crate::codegen) fn select(
    fact: &BackendCallableFact,
    role: MemberRole,
    application: impl FnOnce() -> Result<Callee, Unsupported>,
    origin: (&IrFile, ExprId),
    classifiers: &dyn BackendClassifierSource,
    layouts: &LaidOutClasses,
    module: &mut Module,
) -> Option<Result<PublishedMember, Unsupported>> {
    if !fact.builtin_implementations.is_empty()
        || fact.kind != ExternalCallableKind::Member
        || fact.member_realization != MemberRealization::Dispatch
        || fact.compiler_operation().is_some()
        || fact.owner_is_interface
    {
        return None;
    }
    let owner = library_member_owner(fact)?;
    let identity = classifiers.classifier(owner)?.klib_identity.clone()?;
    // An overridable declaration on a final ordinary class has no subclass implementation to
    // select. Its authenticated KLIB body remains a direct dependency call in both phases.
    if fact
        .klib_body_class_contract
        .as_ref()
        .is_some_and(|contract| contract.proves_final_class(&identity, owner))
    {
        return None;
    }
    let Some(modifiers) = fact.klib_body_declaration_modifiers else {
        return Some(Err(
            "a selected class member without its authenticated declaration modality".into(),
        ));
    };
    if !modifiers.is_overridable() {
        return None;
    }
    let layout = match layouts.published_layout(&identity) {
        Ok(Some(layout)) => layout,
        Ok(None) => {
            return Some(Err(format!(
                "a selected class member without its producer layout: owner={owner:?}, class={identity:?}, declaration={:?}, modality={modifiers:?}",
                fact.dependency_callable,
            )))
        }
        Err(reason) => return Some(Err(reason)),
    };
    Some((|| {
        let callee = application()?;
        let frame = published_dependency_member_frame(origin.0, origin.1, fact, &callee)
            .map_err(str::to_owned)?;
        let identity = library_member_identity(fact, role)
            .ok_or("a published class member without its exact declaration identity")?;
        let slot = *layout
            .declaration_slots
            .get(&identity)
            .ok_or_else(|| {
                format!(
                    "a selected class member without its producer slot binding: owner={owner:?}, declaration={:?}, requested_identity={identity:?}, published_declarations={}, physical_slots={}",
                    fact.dependency_callable,
                    layout.declaration_slots.len(),
                    layout.slot_types.len(),
                )
            })?;
        let signature = layout
            .slot_types
            .get(slot as usize)
            .copied()
            .flatten()
            .ok_or("a published class member slot without its physical signature")?;
        let mut carriers = vec![REFERENCE];
        for &parameter in frame.declared_parameters.iter() {
            carriers.push(super::super::parameter_carrier_of(parameter)?);
        }
        let results: Vec<ValType> = carrier(frame.declared_result)?.into_iter().collect();
        if module.func_type(carriers, results) != signature {
            return Err("a selected class member frame differing from its producer slot".into());
        }
        Ok(PublishedMember {
            table: layout.table_type,
            slot,
            signature,
            frame,
        })
    })())
}
