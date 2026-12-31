//! Hierarchy collection and override-order deduplication of implicit-receiver member properties.

use super::{Checker, CheckerScope, ScopedProperty};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

impl Checker<'_> {
    /// Collect accessible member properties on `owner` and its supertypes, keeping the effective
    /// declaration per property name in override order.
    pub(super) fn scoped_properties(
        &self,
        scope: &CheckerScope<'_>,
        owner: TypeName,
    ) -> Vec<ScopedProperty> {
        let mut properties = Vec::new();
        let selected_receiver = self
            .implicit_receivers(scope)
            .into_iter()
            .find(|receiver| receiver.ty.obj_internal() == Some(owner));
        let applied = selected_receiver
            .map(|receiver| receiver.ty)
            .unwrap_or_else(|| Ty::obj_name(owner));
        let source = self.fed_source();
        collect_scoped_properties(
            self,
            &source,
            applied,
            selected_receiver.map(|receiver| receiver.identity),
            false,
            &mut crate::fx_hash::HashSet::default(),
            &mut properties,
        );
        self.effective_properties(applied, properties)
    }
}

fn collect_scoped_properties(
    checker: &Checker<'_>,
    source: &dyn SymbolSource,
    applied: Ty,
    dispatch_receiver_identity: Option<(usize, usize)>,
    inherited: bool,
    seen: &mut crate::fx_hash::HashSet<TypeName>,
    properties: &mut Vec<ScopedProperty>,
) {
    let Some(owner) = applied.non_null().kotlin_class_internal() else {
        return;
    };
    if !seen.insert(owner) {
        return;
    }
    // An ordinary body-local classifier publishes only its stable identity in Pass 1.
    // During its authoritative lexical check, its resolved parent types live in the
    // checker's bounded active overlay until the complete classifier header is committed.
    // Querying the finalized module provider for that half-built classifier recursively
    // tries to project the very header being checked. Walk the resolved active parents
    // directly; inherited properties still come from the ordinary semantic provider.
    let deferred_body_local = checker
        .resolved_index
        .and_then(|index| {
            index
                .classifier_declaration(owner)
                .map(|declaration| (index, declaration))
        })
        .is_some_and(|(index, declaration)| index.classifier_header(declaration).is_none())
        && checker.resolved_body_local_supertypes.contains_key(&owner);
    if deferred_body_local {
        for parent in checker.body_local_supertypes(applied) {
            collect_scoped_properties(
                checker,
                source,
                parent,
                dispatch_receiver_identity,
                true,
                seen,
                properties,
            );
        }
        return;
    }
    let Some(classifier) = source.classifier(owner) else {
        return;
    };
    crate::trace_compiler!(
        "resolve",
        "scoped properties owner={} applied={applied:?} callables={:?}",
        owner.render(),
        classifier
            .declared_callables
            .iter()
            .map(|(name, callables)| (name, callables.properties().len()))
            .collect::<Vec<_>>(),
    );
    for parent in crate::symbol_resolver::direct_supertypes(source, applied) {
        collect_scoped_properties(
            checker,
            source,
            parent,
            dispatch_receiver_identity,
            true,
            seen,
            properties,
        );
    }
    let bindings = crate::symbol_resolver::classifier_bindings(&classifier, applied);
    for callables in classifier.declared_callables.values() {
        for property in callables.properties().iter().filter(|property| {
            property.kind == crate::libraries::PropKind::Member
                && property.context_count == 0
                && (!inherited
                    || crate::symbol_resolver::member_is_inheritable(property.visibility))
                && checker.callable_accessible(
                    property.visibility,
                    property.owner,
                    property.getter.external_identity,
                )
        }) {
            let ty = crate::symbol_resolver::specialize_signature_output_type(
                source,
                property.ty,
                &bindings,
            );
            let owner_storage_ty = property
                .stable_declaration
                .and_then(|declaration| {
                    checker
                        .resolved_index?
                        .property_for_declaration(declaration)
                })
                .and_then(|property| checker.resolved_index?.property(property))
                .and_then(|property| property.storage_type)
                .map(|storage| {
                    crate::symbol_resolver::specialize_signature_output_type(
                        source,
                        storage.get(),
                        &bindings,
                    )
                })
                .or_else(|| {
                    let source_member = property.source_member?;
                    let class = checker
                        .module
                        .legacy_symbols()?
                        .class_by_type_name(property.owner)?;
                    let storage = class
                        .declared_props
                        .values()
                        .chain(class.contextual_props.values().flatten())
                        .find(|candidate| candidate.source_member == Some(source_member))?
                        .storage_ty?;
                    Some(crate::symbol_resolver::specialize_signature_output_type(
                        source, storage, &bindings,
                    ))
                });
            properties.push(ScopedProperty {
                name: property.name.clone(),
                ty,
                source_visible: property.source_visible,
                owner_storage_ty,
                is_var: property.setter.is_some(),
                owner: property.owner,
                dispatch_receiver_identity,
                class_storage: None,
                enum_entry_property: None,
                source_member: property.source_member,
                stable_declaration: property.stable_declaration,
            });
            crate::trace_compiler!(
                "resolve",
                "scoped property selected owner={} name={} type={ty:?}",
                property.owner.render(),
                property.name,
            );
        }
    }
}

impl Checker<'_> {
    /// One entry per name. The walk visits supertypes before the classifier that declares or
    /// overrides, so the last entry is the effective one. A name declared more than once may be a
    /// fake override of supertypes that do not override one another, which member selection
    /// decides: its called declaration, type and mutability.
    fn effective_properties(
        &self,
        receiver: Ty,
        properties: Vec<ScopedProperty>,
    ) -> Vec<ScopedProperty> {
        let mut declarations = crate::fx_hash::HashMap::<String, Vec<ScopedProperty>>::default();
        let mut names = Vec::new();
        for property in properties.into_iter().rev() {
            let entry = declarations.entry(property.name.clone()).or_default();
            if entry.is_empty() {
                names.push(property.name.clone());
            }
            entry.push(property);
        }
        names
            .into_iter()
            .rev()
            .filter_map(|name| {
                let mut declared = declarations.remove(&name)?;
                let selected = (declared.len() > 1)
                    .then(|| self.resolver().select_member_property(receiver, &name))
                    .flatten();
                let Some((selected_ty, property)) =
                    selected.and_then(|selected| Some((selected.ty, selected.property?)))
                else {
                    return Some(declared.swap_remove(0));
                };
                // A write through this binding targets the declaration that has the setter.
                let target = declared
                    .iter()
                    .position(|candidate| {
                        property.setter_declaration.is_some()
                            && candidate.stable_declaration == property.setter_declaration
                    })
                    .or_else(|| {
                        declared
                            .iter()
                            .position(|candidate| candidate.owner == property.owner)
                    })
                    .unwrap_or(0);
                let mut effective = declared.swap_remove(target);
                effective.ty = selected_ty;
                effective.is_var = property.setter.is_some();
                Some(effective)
            })
            .collect()
    }
}
