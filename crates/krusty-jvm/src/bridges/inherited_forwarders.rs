//! Delegation forwarders a class inherits as implementations of the interfaces it adds, where the
//! superclass generating them stands in another file: its declaration records say what this
//! file's IR does not.

use krusty::backend::SourceClassMembers;
use krusty::fir::{
    ResolvedDelegatedMember, ResolvedDelegatedMemberId, ResolvedInheritedForwarderDeclarations,
};
use krusty::ir::{IrForwarderResults, IrFunctionOverride, IrPropertyOverride};
use krusty::types::{Ty, TypeName};

use super::SuperclassSources;
use crate::backend::SkipReason;
use crate::override_results::boxed_forwarder_result;

impl SuperclassSources<'_> {
    fn delegated_member(
        &self,
        owner: TypeName,
        forwarder: ResolvedDelegatedMemberId,
    ) -> Option<&ResolvedDelegatedMember> {
        self.module
            .source_class_members(owner)?
            .delegated_member(forwarder)
    }

    /// Whether `owner`, which implements a dependency's declaration, does so with a delegation
    /// forwarder: a class of this module declares none of a dependency's members itself, so the
    /// implementation is a method it generates, named as the Kotlin member is and not as the
    /// dependency's method (`getSize` for `java.util.Collection.size`).
    pub(super) fn generates_forwarder(&self, owner: TypeName) -> bool {
        self.module.source_class_members(owner).is_some()
    }

    /// Whether the forwarder `owner` generates returns the wrapper of its scalar `result`.
    pub(super) fn forwarder_boxes_result(
        &self,
        owner: TypeName,
        forwarder: Option<ResolvedDelegatedMemberId>,
        result: Ty,
    ) -> bool {
        let overridden = match forwarder.and_then(|id| self.delegated_member(owner, id)) {
            Some(ResolvedDelegatedMember::Function(function)) if !function.call.suspend => function
                .overridden
                .iter()
                .map(|edge| edge.result.get())
                .collect(),
            Some(ResolvedDelegatedMember::Property(property)) => property
                .overridden
                .iter()
                .map(|edge| edge.ty.get())
                .collect(),
            _ => return false,
        };
        boxed_forwarder_result(&IrForwarderResults {
            declared: result,
            overridden,
        })
        .is_some()
    }

    /// The override edges of the forwarders another file's class with `members` inherits.
    pub(super) fn inherited_forwarder_edges(
        &self,
        members: &SourceClassMembers,
    ) -> Result<(Vec<IrFunctionOverride>, Vec<IrPropertyOverride>), SkipReason> {
        let mut functions = Vec::new();
        let mut properties = Vec::new();
        for inherited in &members.inherited_forwarders {
            match (
                self.delegated_member(inherited.owner, inherited.forwarder),
                &inherited.overridden,
            ) {
                (
                    Some(ResolvedDelegatedMember::Function(function)),
                    ResolvedInheritedForwarderDeclarations::Function(overridden),
                ) => functions.extend(IrFunctionOverride::from_inherited_function(
                    inherited, function, overridden, None,
                )),
                (
                    Some(ResolvedDelegatedMember::Property(property)),
                    ResolvedInheritedForwarderDeclarations::Property(overridden),
                ) => properties.extend(IrPropertyOverride::from_inherited_property(
                    inherited,
                    property,
                    overridden,
                    (None, None),
                )),
                _ => return Err(SkipReason::Bridges),
            }
        }
        Ok((functions, properties))
    }
}
