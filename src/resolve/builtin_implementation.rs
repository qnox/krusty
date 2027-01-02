//! Builtin implementations selected for external members used by a checked source unit, and the
//! overrides of the dependency classes it names ([`class_member_overrides`]).

use crate::fir::{BuiltinImplementation, ExternalCallableId, ExternalMemberFacts};
use crate::symbol_resolver::{builtin_implementation_facts, represented_implementation_facts};
use crate::types::{SemanticCallableOwner, TypeName};

use super::selected_external_members::{
    SelectedExternal, SelectedExternalMembers, SelectsExternalMembers,
};
use super::Checker;

mod class_member_overrides;
pub(crate) use class_member_overrides::record_class_overrides;

pub(super) type Facts = crate::fx_hash::HashMap<ExternalCallableId, Box<[BuiltinImplementation]>>;

/// Derive implementation facts while the checker still owns the normalized source provider.
/// Backends receive the selected declaration identities and this result; they do not traverse
/// the hierarchy or repeat the query.
///
/// The selected declarations are the unit's ledger, which every committed selection records
/// into as the checker makes it (see [`super::selected_external_members`]).
pub(super) fn for_checked_unit(
    checker: &Checker<'_>,
) -> Result<ExternalMemberFacts, ExternalCallableId> {
    let source = checker.libraries;
    let mut facts = Facts::default();
    record_ledger(&mut facts, source, &checker.selected_external_members)?;

    if let Some(index) = checker.resolved_index {
        record_override_edges(&mut facts, index, source, checker.file_index)?;
    }
    let mut facts = ExternalMemberFacts {
        builtin_implementations: facts,
        ..ExternalMemberFacts::default()
    };
    class_member_overrides::record_checked_unit(&mut facts, checker)?;
    Ok(facts)
}

/// Record the facts of a selection committed after its unit was checked.
pub(super) fn record_selection(
    facts: &mut Facts,
    source: &dyn crate::symbol_source::SymbolSource,
    selection: &impl SelectsExternalMembers,
) -> Result<(), ExternalCallableId> {
    let ledger = SelectedExternalMembers::default();
    ledger.record(selection);
    record_ledger(facts, source, &ledger)
}

fn record_ledger(
    facts: &mut Facts,
    source: &dyn crate::symbol_source::SymbolSource,
    ledger: &SelectedExternalMembers,
) -> Result<(), ExternalCallableId> {
    for selected in ledger.snapshot(source) {
        match selected {
            SelectedExternal::Callable(identity) => record_member(facts, source, identity)?,
            SelectedExternal::DefaultProvider(identity) => {
                record_default_provider(facts, source, identity);
            }
            SelectedExternal::Property(identity) => {
                let Some(property) = source.external_property(identity) else {
                    continue;
                };
                record_member(facts, source, property.getter)?;
                if let Some(setter) = property.setter {
                    record_member(facts, source, setter)?;
                }
            }
        }
    }
    Ok(())
}

/// Record checker-computed builtin implementation facts for a default provider (e.g. a `$default`
/// bridge or interface default holder).
pub(crate) fn record_default_provider(
    facts: &mut Facts,
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
) {
    // The provider is realized as its own declaration, which may be the default holder of the
    // selected one rather than an identity-carrying declaration.
    if let Some(realization) = source.external_callable(identity) {
        if let (
            crate::libraries::ExternalCallableKind::Member,
            Some(SemanticCallableOwner::Classifier(owner)),
        ) = (realization.kind, realization.declaration_owner)
        {
            facts.entry(identity).or_insert_with(|| {
                builtin_implementation_facts(source, owner, &realization.callable.name, identity)
            });
        }
    }
}

/// Record checker-computed builtin implementation facts for one selected external member.
pub(crate) fn record_member(
    facts: &mut Facts,
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
) -> Result<(), ExternalCallableId> {
    if let std::collections::hash_map::Entry::Vacant(slot) = facts.entry(identity) {
        // A declaration its provider cannot realize has no backend fact to complete; freezing
        // the unit's dependency facts reports it if the unit's IR references it.
        let Some(realization) = source.external_callable(identity) else {
            return Ok(());
        };
        if let Some(implementations) = realized_member_facts(source, identity, realization)? {
            slot.insert(implementations);
        }
    }
    Ok(())
}

/// Override declarations can be referenced by common IR even when no source body calls them (for
/// example, a data class's generated Any methods). Carry the builtin implementation facts of every
/// external declaration an override edge of a `file_index` declaration names, from the same
/// finalized override plan that FIR lowering uses. Module declarations have their plans from
/// Pass 1; a body-local classifier's plan is published after its checked body, so its publisher
/// records these facts again then. Inherited dependency interface defaults are carried the same
/// way.
pub(crate) fn record_override_edges(
    facts: &mut Facts,
    index: &crate::fir::ResolvedModuleIndex,
    source: &dyn crate::symbol_source::SymbolSource,
    file_index: u32,
) -> Result<(), ExternalCallableId> {
    let file = crate::fir::SourceFileId::from_raw(file_index);
    for &declaration in index.declarations_in_source(file) {
        for edge in index.function_overrides(declaration) {
            for target in [edge.implementation, edge.overridden] {
                if let crate::fir::ResolvedFunctionOverrideTarget::External(identity) = target {
                    record_member(facts, source, identity)?;
                }
            }
        }
        for edge in index.property_overrides(declaration) {
            for target in [edge.implementation, edge.overridden] {
                if let crate::fir::ResolvedPropertyOverrideTarget::External(identity) = target {
                    record_member(facts, source, identity)?;
                }
            }
        }
        // A generated delegation forwarder implements the dependency declarations its delegated
        // interface member overrides, as a source override does.
        for delegation in index
            .classifier_header(declaration)
            .map(|header| &*header.interface_delegations)
            .unwrap_or_default()
        {
            for member in &delegation.members {
                match member {
                    crate::fir::ResolvedDelegatedMember::Function(function) => {
                        for overridden in &function.overridden {
                            if let crate::fir::ResolvedFunctionOverrideTarget::External(identity) =
                                overridden.target
                            {
                                record_member(facts, source, identity)?;
                            }
                        }
                    }
                    crate::fir::ResolvedDelegatedMember::Property(property) => {
                        for overridden in &property.overridden {
                            if let crate::fir::ResolvedPropertyOverrideTarget::External(identity) =
                                overridden.target
                            {
                                record_member(facts, source, identity)?;
                            }
                        }
                    }
                }
            }
        }
        // A classifier that inherits a dependency interface's default body without overriding it
        // dispatches to that declaration (or its holder) from its own class tables, and its
        // compatibility override names the declaration whose annotations it carries.
        for default in index.inherited_defaults(declaration).into_iter().flatten() {
            if let Some(
                crate::fir::InheritedDefaultAnnotationOrigin::Function(
                    crate::fir::ResolvedFunctionOverrideTarget::External(identity),
                )
                | crate::fir::InheritedDefaultAnnotationOrigin::Getter(
                    crate::fir::ResolvedPropertyOverrideTarget::External(identity),
                )
                | crate::fir::InheritedDefaultAnnotationOrigin::Setter(
                    crate::fir::ResolvedPropertyOverrideTarget::External(identity),
                ),
            ) = default.annotation_origin
            {
                record_member(facts, source, identity)?;
            }
            let (crate::fir::InheritedDefaultBody::DependencyInterfaceMethod(identity)
            | crate::fir::InheritedDefaultBody::DependencyHolder(identity)) = default.body
            else {
                continue;
            };
            record_member(facts, source, identity)?;
        }
    }
    Ok(())
}

/// [`record_override_edges`] for a `file_index` whose body-local override plans were just
/// published outside a checked unit, such as the classifiers of a retained inline body.
pub(crate) fn published_override_facts(
    index: &crate::fir::ResolvedModuleIndex,
    symbols: &super::SymbolTable,
    file_index: u32,
) -> Result<Facts, ExternalCallableId> {
    use super::CheckerSymbolEnvironment;
    let mut facts = Facts::default();
    record_override_edges(&mut facts, index, symbols.libraries(), file_index)?;
    Ok(facts)
}

/// The builtin implementations of the selected external member `identity`, from its own
/// declaration: its declaring classifier and its property-or-function name. A declaration that is
/// not a member dispatches to nothing.
pub(crate) fn for_external_member(
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
) -> Result<Box<[BuiltinImplementation]>, ExternalCallableId> {
    Ok(member_facts(source, identity)?.unwrap_or_default())
}

/// [`for_external_member`] for a member declaration; `None` for a declaration that is not one.
fn member_facts(
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
) -> Result<Option<Box<[BuiltinImplementation]>>, ExternalCallableId> {
    let realization = source.external_callable(identity).ok_or(identity)?;
    realized_member_facts(source, identity, realization)
}

fn realized_member_facts(
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
    realization: crate::libraries::ExternalCallableRealization,
) -> Result<Option<Box<[BuiltinImplementation]>>, ExternalCallableId> {
    Ok(realized_member(source, identity, realization)?
        .map(|(owner, name)| builtin_implementation_facts(source, owner, &name, identity)))
}

/// The declaring classifier and property-or-function name of the member `identity`; `None` for a
/// declaration that is not a member.
fn realized_member(
    source: &dyn crate::symbol_source::SymbolSource,
    identity: ExternalCallableId,
    realization: crate::libraries::ExternalCallableRealization,
) -> Result<Option<(TypeName, String)>, ExternalCallableId> {
    if realization.callable.external_identity != Some(identity) {
        return Err(identity);
    }
    if realization.kind != crate::libraries::ExternalCallableKind::Member {
        return Ok(None);
    }
    let Some(SemanticCallableOwner::Classifier(owner)) = realization.declaration_owner else {
        return Err(identity);
    };
    let name = match realization.callable.external_property_identity {
        Some(property) => {
            let property = source.external_property(property).ok_or(identity)?;
            if property.getter != identity && property.setter != Some(identity) {
                return Err(identity);
            }
            property.name
        }
        None => realization.callable.name.to_string(),
    };
    Ok(Some((owner, name)))
}

/// The overrides of a target's `represented` classes, which the checker adds to a selected
/// member's builtin implementations at the handoff: only the target knows which builtin classes
/// it carries in a representation of its own.
#[derive(Clone, Copy)]
pub(crate) struct RepresentedOverrides<'a> {
    source: &'a dyn crate::symbol_source::SymbolSource,
    represented: &'a [TypeName],
}

impl<'a> RepresentedOverrides<'a> {
    pub(crate) fn new(
        source: &'a dyn crate::symbol_source::SymbolSource,
        represented: &'a [TypeName],
    ) -> Self {
        Self {
            source,
            represented,
        }
    }

    /// The complete facts of a member that realization calls on its own, which no source selection
    /// names and the checker therefore recorded nothing for.
    pub(crate) fn of_runtime_member(
        &self,
        identity: ExternalCallableId,
    ) -> Result<Box<[BuiltinImplementation]>, ExternalCallableId> {
        self.complete(identity, &for_external_member(self.source, identity)?)
    }

    /// `facts`, the builtin implementations selected for `identity`, with the overrides of the
    /// represented classes below the member's owner. Completion is idempotent: an override
    /// already present is not added again, so a fact completes to the same value whichever path
    /// recorded it.
    pub(crate) fn complete(
        &self,
        identity: ExternalCallableId,
        facts: &[BuiltinImplementation],
    ) -> Result<Box<[BuiltinImplementation]>, ExternalCallableId> {
        if self.represented.is_empty() {
            return Ok(facts.into());
        }
        let realization = self.source.external_callable(identity).ok_or(identity)?;
        let Some((owner, name)) = realized_member(self.source, identity, realization)? else {
            return Ok(facts.into());
        };
        let mut implementations = facts.to_vec();
        for fact in
            represented_implementation_facts(self.source, self.represented, owner, &name, identity)
        {
            if !implementations.contains(&fact) {
                implementations.push(fact);
            }
        }
        Ok(implementations.into_boxed_slice())
    }
}

#[cfg(test)]
mod tests;
