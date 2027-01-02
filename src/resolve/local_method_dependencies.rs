//! Dependency-order checking for body-local class methods.
//!
//! A local or anonymous classifier is checked on its Pass-2 lexical rung. Its methods are emitted
//! in source order, but an earlier body may call a later method whose result is inferred from that
//! later body. This bounded scheduler checks the selected declaration on demand, in the same
//! checker and scope chain, and marks it consumed so the ordinary stream never checks it twice.

use super::*;
use crate::types::TyKind;

/// The body-local members whose check is complete, so the ordinary stream never repeats it.
///
/// A scratch check of a local class (capture discovery) drops the diagnostics it produces, yet the
/// members it completes are not checked again. Their diagnostics are kept here, by member, and
/// reported when the ordinary stream reaches the completed member.
#[derive(Default)]
pub(super) struct CompletedLocalMethods {
    completed: crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    started: crate::fx_hash::HashMap<crate::fir::DeclarationId, usize>,
    scratch_diagnostics:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, Vec<crate::diag::Diagnostic>>,
}

impl CompletedLocalMethods {
    pub(super) fn contains(&self, declaration: &crate::fir::DeclarationId) -> bool {
        self.completed.contains(declaration)
    }

    fn begin(&mut self, declaration: crate::fir::DeclarationId, diagnostics: usize) {
        self.started.insert(declaration, diagnostics);
    }

    /// Mark `declaration` complete. During a scratch check its diagnostics, which the check is
    /// about to drop, move aside for the ordinary stream.
    fn complete(
        &mut self,
        declaration: crate::fir::DeclarationId,
        diagnostics: &mut Vec<crate::diag::Diagnostic>,
        scratch: bool,
    ) {
        self.completed.insert(declaration);
        let Some(start) = self.started.remove(&declaration) else {
            return;
        };
        if scratch && start <= diagnostics.len() {
            self.scratch_diagnostics
                .insert(declaration, diagnostics.drain(start..).collect());
        }
    }
}

fn local_receiver_input_bounds(
    arguments: &[Ty],
    parameters: &TParams,
    captured_extra_bounds: impl Fn(Ty) -> Vec<Ty>,
) -> crate::libraries::ReceiverInputBounds {
    crate::libraries::ReceiverInputBounds::from_declared(arguments.iter().filter_map(|&argument| {
        let identity = argument.non_null().ty_param_name()?;
        let primary = argument.non_null().ty_param_bound()?;
        let extra = parameters
            .bindings()
            .find(|(_, binding)| binding.non_null().ty_param_name() == Some(identity))
            .map(|(source, _)| parameters.extra_bounds_of(source))
            .unwrap_or_else(|| captured_extra_bounds(argument));
        Some((
            identity.to_owned(),
            std::iter::once(primary).chain(extra).collect(),
        ))
    }))
}

#[cfg(test)]
mod receiver_input_tests {
    use super::*;

    #[test]
    fn a_shadowed_captured_formal_keeps_its_own_complete_bounds() {
        let number = Ty::obj("kotlin/Number");
        let first = Ty::obj("sample/First");
        let second = Ty::obj("sample/Second");
        let own = Ty::ty_param("local:T", number);
        let captured = Ty::ty_param("outer:T", first);
        let dependent = Ty::ty_param("local:U", captured);
        let mut parameters = TParams::default();
        parameters.insert_binding("T", own, vec![second]);
        parameters.insert_binding("U", dependent, vec![second]);
        let bounds =
            local_receiver_input_bounds(&[own, dependent, captured], &parameters, |argument| {
                assert_eq!(argument, captured);
                vec![second]
            });
        assert_eq!(bounds.get("local:T"), Some([number, second].as_slice()));
        assert_eq!(bounds.get("local:U"), Some([captured, second].as_slice()));
        assert_eq!(bounds.get("outer:T"), Some([first, second].as_slice()));
    }
}

#[derive(Clone)]
pub(super) struct LocalMethodDependency {
    source: crate::libraries::SourceMember,
    owner: DeclId,
    method: usize,
    properties: Vec<ScopedProperty>,
    this_labels: Vec<ReceiverLabel>,
    extension_receiver_labels: Vec<(usize, Span)>,
    lexical_class_context: Vec<TypeName>,
    exact_anonymous_class_roots: crate::fx_hash::HashSet<TypeName>,
    static_companion_this: Option<crate::symbol_resolver::ClassifierCompanionInstance>,
    static_singleton_this: Option<SingletonValue>,
    this_extension_receiver: Option<Span>,
}

/// Result of joining an `override` method to its own declaration for override matching.
pub(super) enum OverrideImplementation {
    Bound(Box<crate::libraries::FunctionInfo>),
    Absent,
    /// This phase cannot bind the parser method to a stable declaration.
    Unbound,
}

pub(super) enum LocalMethodDemand {
    NotScheduled,
    Complete(Option<Ty>),
    Recursive,
}

impl Checker<'_> {
    /// The return type inferred so far for the method `receiver` declares with `params`.
    pub(super) fn inferred_member_ret(
        &self,
        receiver: Ty,
        name: &str,
        params: &[Ty],
    ) -> Option<Ty> {
        let internal = receiver.obj_internal()?;
        self.inferred_method_rets
            .get(&(internal, name.to_string(), params.to_vec()))
            .copied()
    }

    fn hierarchy_has_active_local_members(&self, receiver: Ty) -> bool {
        let source = self.fed_source();
        let mut pending = vec![crate::symbol_resolver::member_scope_receiver(receiver)];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop() {
            let Some(owner) = current.obj_internal() else {
                continue;
            };
            if !seen.insert(owner) {
                continue;
            }
            if self.resolved_body_local_supertypes.contains_key(&owner)
                || self.checked_local_methods.contains_key(&owner)
            {
                return true;
            }
            pending.extend(crate::symbol_resolver::direct_supertypes(&source, current));
        }
        false
    }

    /// Select the one inherited declaration whose invariant input shape this body-local method
    /// overrides. This runs only over typed provider candidates; the method's still-pending result
    /// is deliberately irrelevant to default availability, while the completed override plan later
    /// validates covariance and freezes the same stable declaration edge.
    fn inherited_body_local_default_candidate(
        &self,
        owner: TypeName,
        implementation: &crate::libraries::FunctionInfo,
    ) -> Option<(
        crate::libraries::FunctionInfo,
        crate::fir::ResolvedFunctionOverrideTarget,
    )> {
        let source = self.fed_source();
        let matches_override = |candidate: &crate::libraries::FunctionInfo| {
            if candidate.kind != implementation.kind
                || candidate.visibility == Visibility::Private
                || candidate.flags.is_final
            {
                return false;
            }
            crate::symbol_resolver::function_input_shapes_match(&source, candidate, implementation)
        };
        let identity = |candidate: &crate::libraries::FunctionInfo| {
            if let Some(provider) = candidate.callable.external_default_provider {
                return Some(crate::fir::ResolvedFunctionOverrideTarget::External(
                    provider,
                ));
            }
            if let Some(declaration) = candidate.stable_declaration {
                if let Some(provider) = self.body_local_default_providers.get(&declaration) {
                    return Some(*provider);
                }
                let callable = self
                    .resolved_index
                    .and_then(|index| index.callable_for_declaration(declaration))?;
                return Some(
                    self.resolved_index?
                        .callable_default_provider(callable.id)
                        .unwrap_or(crate::fir::ResolvedFunctionOverrideTarget::Module(
                            callable.id,
                        )),
                );
            }
            candidate
                .callable
                .external_identity
                .map(crate::fir::ResolvedFunctionOverrideTarget::External)
        };

        let direct_supertypes = |receiver| {
            let active = self.body_local_supertypes(receiver);
            if active.is_empty() {
                crate::symbol_resolver::direct_supertypes(&source, receiver)
            } else {
                active
            }
        };
        let mut rung = direct_supertypes(Ty::obj_name(owner));
        let mut seen = crate::fx_hash::HashSet::default();
        while !rung.is_empty() {
            let mut next = Vec::new();
            let mut candidates = Vec::new();
            for supertype in rung {
                if !seen.insert(supertype) {
                    continue;
                }
                let declared = self
                    .body_local_declared_member_candidates_at(
                        supertype,
                        &implementation.callable.name,
                    )
                    .0;
                candidates.extend(
                    declared
                        .into_iter()
                        .filter(|candidate| matches_override(candidate))
                        .filter(|candidate| {
                            candidate
                                .call_sig
                                .param_defaults
                                .iter()
                                .any(|default| *default)
                        }),
                );
                next.extend(direct_supertypes(supertype));
            }
            if let Some(selected) = candidates.first().cloned() {
                let selected_identity = identity(&selected);
                if selected_identity.is_some()
                    && candidates
                        .iter()
                        .all(|candidate| identity(candidate) == selected_identity)
                {
                    return Some((selected, selected_identity?));
                }
                return None;
            }
            rung = next;
        }
        None
    }

    /// Normalize inherited default availability on one declaration candidate at the active
    /// body-local hierarchy boundary. Revisited postponed expressions may republish the same
    /// declaration before or after its surrounding classifier bodies, but selection must observe
    /// the semantic override edge derived from the current stable owner/hierarchy identities, not
    /// whichever transient publication happened last.
    fn apply_inherited_body_local_defaults(
        &self,
        owner: TypeName,
        candidate: &mut crate::libraries::FunctionInfo,
    ) -> Option<crate::fir::ResolvedFunctionOverrideTarget> {
        let is_override = candidate.stable_declaration.is_some_and(|declaration| {
            self.resolved_index
                .and_then(|index| index.declaration_header(declaration))
                .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::OVERRIDE))
        });
        if !is_override
            || candidate
                .call_sig
                .param_defaults
                .iter()
                .any(|default| *default)
        {
            return None;
        }
        let (inherited, provider) =
            self.inherited_body_local_default_candidate(owner, candidate)?;
        candidate.call_sig.param_defaults = inherited.call_sig.param_defaults;
        candidate.call_sig.required = inherited.call_sig.required;
        candidate.default_values = inherited.default_values;
        candidate.callable.external_default_provider = inherited
            .callable
            .external_default_provider
            .or(inherited.callable.external_identity);
        candidate.callable.default_realization = inherited.callable.default_realization;
        Some(provider)
    }

    /// The complete member family visible on `receiver`, including headers published by classifiers
    /// in the active bounded body. The immutable symbol provider cannot contain those headers when
    /// their results are inferred on this Pass-2 lexical rung, so every member consumer must use
    /// this one hierarchy traversal instead of independently querying the provider or transient
    /// overlay.
    pub(super) fn body_local_member_overload_rung(
        &self,
        receiver: Ty,
        name: &str,
    ) -> (Ty, Vec<crate::libraries::FunctionInfo>, bool) {
        let body_local_receiver = self.hierarchy_has_active_local_members(receiver)
            || crate::symbol_resolver::member_scope_receiver(receiver)
                .obj_internal()
                .is_some_and(|owner| {
                    // A local classifier whose header is already published (one declared in another
                    // body) answers through the provider's member scope. Only an incomplete header or
                    // an active overlay anywhere in this receiver's hierarchy needs the bounded union.
                    self.resolved_index.is_some_and(|index| {
                        index
                            .classifier_declaration(owner)
                            .is_some_and(|declaration| {
                                index.classifier_header(declaration).is_none()
                                    && index.declaration_header(declaration).is_some_and(|header| {
                                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                                    })
                            })
                    })
                });
        if !body_local_receiver {
            return (
                crate::symbol_resolver::member_scope_receiver(receiver),
                self.stable_receiver_callables(receiver, name)
                    .functions()
                    .iter()
                    .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
                    .cloned()
                    .collect(),
                false,
            );
        }
        let receiver = crate::symbol_resolver::member_scope_receiver(receiver);
        let source = self.fed_source();
        let mut functions = crate::libraries::FunctionSet::default();
        let mut queue = std::collections::VecDeque::from([(receiver, 0u32)]);
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some((current, depth)) = queue.pop_front() {
            let Some(owner) = crate::symbol_resolver::member_scope_receiver(current).obj_internal()
            else {
                continue;
            };
            if !seen.insert(owner) {
                continue;
            }
            let (mut declared, _) = self.body_local_declared_member_candidates_at(current, name);
            for candidate in &mut declared {
                if self.resolved_body_local_supertypes.contains_key(&owner)
                    || self.checked_local_methods.contains_key(&owner)
                {
                    let _ = self.apply_inherited_body_local_defaults(owner, candidate);
                }
                candidate.receiver_rank += depth;
            }
            functions.overloads.extend(declared);

            // Ownership, not an empty result, selects the source of direct edges. An active local
            // classifier with no declared supertype must not retry a provider path; an ordinary
            // classifier always exposes its direct edges through the common hierarchy model.
            let supertypes = if self.resolved_body_local_supertypes.contains_key(&owner) {
                self.body_local_supertypes(current)
            } else {
                crate::symbol_resolver::direct_supertypes(&source, current)
            };
            queue.extend(
                supertypes
                    .into_iter()
                    .map(|supertype| (supertype, depth + 1)),
            );
        }
        crate::symbol_resolver::normalize_inherited_member_functions(&source, &mut functions);
        // This custom traversal exists only for an active body-local receiver. Even when the
        // selected declaration itself comes from a provider supertype, callers must replace the
        // provider-only root inventory with this complete hierarchy family.
        (receiver, functions.overloads, true)
    }

    /// Publish the applied layout and its complete declaration input bounds together.
    pub(super) fn record_body_local_classifier_arguments(
        &mut self,
        declaration: crate::fir::DeclarationId,
        arguments: &[Ty],
        parameters: &TParams,
        scope: &CheckerScope<'_>,
    ) {
        let bounds = local_receiver_input_bounds(arguments, parameters, |argument| {
            self.semantic_tparam_extra_bounds(scope, argument)
        });
        self.checked_local_classifier_input_bounds
            .insert(declaration, bounds);
        self.checked_local_classifier_type_arguments
            .insert(declaration, arguments.to_vec());
    }

    /// Candidate union at one exact receiver rung. The provider and active checked-local overlay
    /// contribute the same normalized shape; callers decide whether to stop at this rung or combine
    /// several direct supertypes for override matching.
    pub(super) fn body_local_classifier_bindings(
        &self,
        owner: TypeName,
        receiver: Ty,
    ) -> Option<(
        crate::symbol_resolver::GSigBinds,
        &crate::libraries::ReceiverInputBounds,
    )> {
        let declaration = self.resolved_index?.classifier_declaration(owner)?;
        let declaration_arguments = self
            .checked_local_classifier_type_arguments
            .get(&declaration)?;
        let receiver = crate::symbol_resolver::member_scope_receiver(receiver);
        let applied_arguments = receiver.type_args();
        if declaration_arguments.len() != applied_arguments.len() {
            return None;
        }
        let bindings = declaration_arguments
            .iter()
            .zip(applied_arguments)
            .map(|(formal, &argument)| {
                Some((
                    crate::types::TyParamName::from(formal.ty_param_name()?),
                    argument,
                ))
            })
            .collect::<Option<crate::symbol_resolver::GSigBinds>>()?;
        let input_bounds = self
            .checked_local_classifier_input_bounds
            .get(&declaration)?;
        Some((bindings, input_bounds))
    }

    /// The declaration a class method overriding a supertype member is matched as. Pass 2 binds
    /// the parser method to its stable declaration and reads that exact declaration: from the
    /// provider (HIDDEN members included) or the finalized index when it has a signature, and
    /// otherwise from its own header, because a body-local method whose result is inferred on
    /// this rung has none yet. Without a resolved index the parser coordinate is the join.
    pub(super) fn override_implementation(
        &mut self,
        class_scope: &CheckerScope<'_>,
        class: DeclId,
        method: &FunDecl,
        receiver: Ty,
        declaration: Option<crate::fir::DeclarationId>,
        source_member: crate::libraries::SourceMember,
    ) -> OverrideImplementation {
        let declared = crate::symbol_resolver::declared_member_declarations(
            &self.fed_source(),
            receiver,
            &method.name,
        )
        .into_parts()
        .0
        .overloads;
        if self.resolved_index.is_none() {
            if !declared.is_empty()
                && declared
                    .iter()
                    .all(|candidate| candidate.source_member.is_none())
            {
                return OverrideImplementation::Unbound;
            }
            return declared
                .into_iter()
                .find(|candidate| candidate.source_member == Some(source_member))
                .map_or(OverrideImplementation::Absent, |candidate| {
                    OverrideImplementation::Bound(Box::new(candidate))
                });
        }
        // A visit whose active binding does not own this parser method cannot bind it; the
        // Pass-2 visit of the declaring unit owns that binding and this diagnostic.
        let Some(declaration) = declaration else {
            return OverrideImplementation::Unbound;
        };
        if let Some(found) = declared
            .into_iter()
            .find(|candidate| candidate.stable_declaration == Some(declaration))
        {
            return OverrideImplementation::Bound(Box::new(found));
        }
        let header = self.body_local_method_candidate(
            class_scope,
            class,
            method,
            source_member,
            declaration,
        );
        if let Some(finalized) = header.as_ref().and_then(|(owner, _)| {
            let owner_is_interface =
                matches!(self.file.decl(class), Decl::Class(class) if class.is_interface());
            self.module
                .finalized_function(declaration, *owner, owner_is_interface)
        }) {
            return OverrideImplementation::Bound(Box::new(finalized));
        }
        header.map_or(OverrideImplementation::Absent, |(_, candidate)| {
            OverrideImplementation::Bound(Box::new(candidate))
        })
    }

    pub(super) fn body_local_declared_member_candidates_at(
        &self,
        receiver: Ty,
        name: &str,
    ) -> (Vec<crate::libraries::FunctionInfo>, bool) {
        self.body_local_declared_callable_candidates_at(receiver, name, |kind| {
            kind == crate::libraries::FnKind::Member
        })
    }

    /// The callables of `kind`s `wanted` that the classifier at `receiver` declares, with its
    /// body-local overlay applied.
    pub(super) fn body_local_declared_callable_candidates_at(
        &self,
        receiver: Ty,
        name: &str,
        wanted: impl Fn(crate::libraries::FnKind) -> bool,
    ) -> (Vec<crate::libraries::FunctionInfo>, bool) {
        let mut candidates =
            crate::symbol_resolver::declared_member_callables(&self.fed_source(), receiver, name)
                .functions()
                .iter()
                .filter(|candidate| wanted(candidate.kind))
                .cloned()
                .collect::<Vec<_>>();
        let mut contains_body_local = false;
        if let Some(owner) = crate::symbol_resolver::member_scope_receiver(receiver).obj_internal()
        {
            let classifier_bindings = self.body_local_classifier_bindings(owner, receiver);
            if let Some(local) = self
                .checked_local_methods
                .get(&owner)
                .and_then(|methods| methods.get(name))
            {
                for candidate in local.iter().filter(|candidate| wanted(candidate.kind)) {
                    let Some((classifier_bindings, input_bounds)) = classifier_bindings.as_ref()
                    else {
                        // The active classifier layout and the applied receiver are one checked
                        // contract. A partial or mismatched layout cannot publish an unspecialized
                        // member candidate as if it were semantically complete.
                        continue;
                    };
                    contains_body_local = true;
                    let mut candidate = candidate.clone();
                    crate::symbol_resolver::specialize_member_function(
                        &self.fed_source(),
                        receiver,
                        &mut candidate,
                        classifier_bindings,
                        input_bounds,
                    );
                    if let Some(existing) = candidates.iter().position(|existing| {
                        existing.stable_declaration == candidate.stable_declaration
                    }) {
                        candidates[existing] = candidate;
                    } else {
                        candidates.push(candidate);
                    }
                }
            }
        }
        (candidates, contains_body_local)
    }

    /// Register all selected body-local methods of `class` before its source-order method walk
    /// begins.
    pub(super) fn register_local_class_method_dependencies(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: DeclId,
        class: &ClassDecl,
        properties: &[ScopedProperty],
    ) {
        for (method_index, method) in class.methods.iter().enumerate() {
            let source_member = crate::libraries::SourceMember::Class {
                file: self.file_index,
                owner: owner.0,
                method: method_index as u32,
            };
            let selected = if self.signature_defaults_only {
                true
            } else {
                self.selected_body_declarations
                    .as_ref()
                    .is_none_or(|selected| selected.contains(&method.span))
            };
            if selected {
                self.register_local_method_dependency(
                    scope,
                    owner,
                    method_index,
                    method,
                    properties,
                    source_member,
                );
            }
        }
    }

    /// Register one selected body-local member before the class's source-order method walk begins.
    /// Stable declaration identity coordinates the dependency; parser coordinates remain confined
    /// to the active unit and are used only to fetch the already-reparsed declaration body.
    fn register_local_method_dependency(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: DeclId,
        method: usize,
        function: &FunDecl,
        properties: &[ScopedProperty],
        source: crate::libraries::SourceMember,
    ) {
        if self.active_declarations.is_none() {
            return;
        }
        let Some(declaration) = self.active_source_member_declaration(source) else {
            return;
        };
        if self.capture_scope.is_some() {
            if let Some((_, candidate)) =
                self.body_local_method_candidate(scope, owner, function, source, declaration)
            {
                self.publish_body_local_operator_relation(declaration, &candidate);
            }
            return;
        }
        if self.has_finalized_signature(Some(declaration)) {
            self.publish_finalized_body_local_method_candidate(owner, function, declaration);
            return;
        }
        self.publish_body_local_method_candidate(scope, owner, function, source, declaration);
        self.local_method_dependencies.insert(
            declaration,
            LocalMethodDependency {
                source,
                owner,
                method,
                properties: properties.to_vec(),
                this_labels: self.this_labels.clone(),
                extension_receiver_labels: self.extension_receiver_labels.clone(),
                lexical_class_context: self.lexical_class_context.clone(),
                exact_anonymous_class_roots: self.exact_anonymous_class_roots.clone(),
                static_companion_this: self.static_companion_this.clone(),
                static_singleton_this: self.static_singleton_this.clone(),
                this_extension_receiver: self.this_extension_receiver,
            },
        );
    }

    fn publish_body_local_operator_relation(
        &mut self,
        declaration: crate::fir::DeclarationId,
        candidate: &crate::libraries::FunctionInfo,
    ) {
        let selected = {
            let Some(index) = self.resolved_index else {
                return;
            };
            let source = self.fed_source();
            crate::resolve::operator_override_relations::select_candidate(
                index,
                &source,
                declaration,
                candidate,
            )
        };
        let Some(selected) = selected else {
            return;
        };
        match self.checked_operator_equals_relations.entry(declaration) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(selected);
            }
            std::collections::hash_map::Entry::Occupied(entry) => {
                assert_eq!(
                    *entry.get(),
                    selected,
                    "one active local declaration must retain one exact Any.equals target"
                );
            }
        }
    }

    /// Expose an already-finalized local method on the active local-class provider boundary. The
    /// immutable module index owns its signature, but a deferred local classifier has no immutable
    /// classifier projection yet; publishing the exact declaration candidate keeps both sources in
    /// the same stable-identity union used by inferred local methods.
    fn publish_finalized_body_local_method_candidate(
        &mut self,
        owner: DeclId,
        function: &FunDecl,
        declaration: crate::fir::DeclarationId,
    ) {
        let (owner_name, owner_is_interface) = match self.file.decl(owner) {
            Decl::Class(class) => match self.active_classifier_internal(owner, class) {
                Some(owner_name) => (owner_name, class.is_interface()),
                None => return,
            },
            Decl::Fun(_) | Decl::Property(_) => return,
        };
        let Some(mut candidate) =
            self.module
                .finalized_function(declaration, owner_name, owner_is_interface)
        else {
            return;
        };
        self.body_local_default_providers.remove(&declaration);
        if let Some(provider) = self.apply_inherited_body_local_defaults(owner_name, &mut candidate)
        {
            self.body_local_default_providers
                .insert(declaration, provider);
        }
        self.publish_body_local_operator_relation(declaration, &candidate);
        let candidates = self
            .checked_local_methods
            .entry(owner_name)
            .or_default()
            .entry(function.name.clone())
            .or_default();
        if let Some(existing) = candidates
            .iter_mut()
            .find(|existing| existing.stable_declaration == Some(declaration))
        {
            *existing = candidate;
        } else {
            candidates.push(candidate);
        }
    }

    /// Publish one active body-local method header before source-order body checking starts. The
    /// return of an expression-bodied declaration may remain `Pending` in this transient candidate;
    /// selection of that exact stable declaration immediately forces its registered body dependency,
    /// and no pending type is allowed into checked FIR.
    fn publish_body_local_method_candidate(
        &mut self,
        class_scope: &CheckerScope<'_>,
        owner: DeclId,
        function: &FunDecl,
        source: crate::libraries::SourceMember,
        declaration: crate::fir::DeclarationId,
    ) {
        let Some((owner_name, mut candidate)) =
            self.body_local_method_candidate(class_scope, owner, function, source, declaration)
        else {
            return;
        };
        self.body_local_default_providers.remove(&declaration);
        if let Some(provider) = self.apply_inherited_body_local_defaults(owner_name, &mut candidate)
        {
            self.body_local_default_providers
                .insert(declaration, provider);
        }
        self.publish_body_local_operator_relation(declaration, &candidate);
        let candidates = self
            .checked_local_methods
            .entry(owner_name)
            .or_default()
            .entry(function.name.clone())
            .or_default();
        if let Some(existing) = candidates
            .iter_mut()
            .find(|existing| existing.stable_declaration == candidate.stable_declaration)
        {
            *existing = candidate;
        } else {
            candidates.push(candidate);
        }
    }

    /// The normalized candidate of one active body-local method, read from its header in the
    /// class scope. Its result is `Pending` while an expression body is still being inferred.
    fn body_local_method_candidate(
        &mut self,
        class_scope: &CheckerScope<'_>,
        owner: DeclId,
        function: &FunDecl,
        source: crate::libraries::SourceMember,
        declaration: crate::fir::DeclarationId,
    ) -> Option<(TypeName, crate::libraries::FunctionInfo)> {
        let (owner_name, owner_is_interface) = match self.file.decl(owner) {
            Decl::Class(class) => (
                self.active_classifier_internal(owner, class)?,
                class.is_interface(),
            ),
            Decl::Fun(_) | Decl::Property(_) => return None,
        };

        let method_scope = class_scope.child(ScopeKind::Function { receiver: None });
        let method_scope = &method_scope;
        let method_tparams = method_scope
            .visible_tparams()
            .symbolic_extended_with(
                &function.type_params,
                &function.type_param_bounds,
                &|name| self.select_classifier(method_scope, name).found(),
            )
            .alpha_renamed_declaration(
                &function.type_params,
                self.compilation_id,
                self.file_index,
                function.signature_span.lo,
            );
        method_scope.declare_tparams(&function.type_params, &method_tparams, |name| {
            function.reified_type_params.contains(name)
        });

        let receiver = function
            .receiver
            .as_ref()
            .map(|receiver| self.type_ref_ty_silent(method_scope, receiver));
        let params = function
            .params
            .iter()
            .map(|parameter| {
                semantic_value_parameter_ty(
                    self.type_ref_ty_silent(method_scope, &parameter.ty),
                    parameter.is_vararg,
                )
            })
            .collect::<Vec<_>>();
        let result = function.ret.as_ref().map_or_else(
            || match function.body {
                FunBody::Expr(_) => Ty::Pending,
                FunBody::Block(_) | FunBody::None => Ty::Unit,
            },
            |result| self.type_ref_ty_silent(method_scope, result),
        );
        let formal_bounds = function
            .type_params
            .iter()
            .map(|parameter| {
                function
                    .type_param_bounds
                    .iter()
                    .filter(|(owner, _)| owner == parameter)
                    .map(|(_, bound)| self.type_ref_ty_silent(method_scope, bound))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let generic_sig = (!function.type_params.is_empty()).then(|| {
            source_generic_signature_from_tparams(
                function,
                &method_tparams,
                receiver,
                params.clone(),
                result,
                inferred_return_type_parameter(self.file, function),
                formal_bounds,
            )
        });
        let lambda_param_types = function
            .params
            .iter()
            .map(
                |parameter| match self.type_ref_ty_silent(method_scope, &parameter.ty).kind() {
                    TyKind::Fun(shape) => shape.params.clone(),
                    _ => Vec::new(),
                },
            )
            .collect::<Vec<_>>();
        let defaults = function
            .params
            .iter()
            .map(|parameter| parameter.default.is_some())
            .collect::<Vec<_>>();
        let signature = Signature {
            params: params.clone(),
            ret: result,
            generic_sig,
            projected_return_hazard: has_projected_generic_return_hazard(self.file, function),
            flags: SigFlags::default()
                .with_vararg(function.params.iter().any(|parameter| parameter.is_vararg))
                .with_is_inline(function.is_inline())
                .with_is_operator(function.is_operator())
                .with_is_infix(function.is_infix())
                .with_is_override(function.is_override())
                .with_is_final(function.is_final())
                .with_is_suspend(function.is_suspend())
                .with_has_reified_type_params(!function.reified_type_params.is_empty())
                .with_is_abstract(function.is_abstract()),
            annotations: function
                .annotations
                .iter()
                .filter_map(|annotation| {
                    self.annotation_identity_in_scope(method_scope, annotation)
                })
                .collect(),
            equality_bound: function
                .params
                .iter()
                .find_map(|parameter| self.equality_bound_parameter_ty(method_scope, parameter)),
            vararg_index: function
                .params
                .iter()
                .position(|parameter| parameter.is_vararg),
            required: crate::libraries::required_arity(params.len(), &defaults),
            param_defaults: defaults.into(),
            exact_params: function
                .params
                .iter()
                .map(|parameter| {
                    self.file
                        .type_annotations
                        .get(&parameter.ty.span.lo)
                        .into_iter()
                        .flatten()
                        .any(|annotation| {
                            self.annotation_identity_in_scope(method_scope, annotation)
                                == Some(type_name("kotlin/internal/Exact"))
                        })
                })
                .collect(),
            no_infer_params: function
                .params
                .iter()
                .map(|parameter| {
                    self.file
                        .type_annotations
                        .get(&parameter.ty.span.lo)
                        .into_iter()
                        .flatten()
                        .any(|annotation| {
                            self.annotation_identity_in_scope(method_scope, annotation)
                                == Some(type_name("kotlin/internal/NoInfer"))
                        })
                })
                .collect(),
            implicit_integer_coercion: function
                .params
                .iter()
                .map(|parameter| {
                    self.parameter_has_implicit_integer_coercion(
                        method_scope,
                        &parameter.annotations,
                    )
                })
                .collect(),
            param_default_values: vec![None; params.len()],
            param_names: function
                .params
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect(),
            parameter_identities: function
                .params
                .iter()
                .enumerate()
                .map(|(ordinal, parameter)| {
                    crate::fir::ResolvedParameterIdentity::declared(
                        ordinal as u32,
                        &parameter.name,
                        parameter.context_kind,
                    )
                })
                .collect(),
            lambda_param_types,
            lambda_recv: function
                .params
                .iter()
                .map(|parameter| parameter.ty.fun_has_receiver())
                .collect(),
            inline_modifiers: function
                .params
                .iter()
                .map(super::written_inline_modifier)
                .collect(),
            visibility: function.visibility,
            context_count: function.context_count,
            source_decl: None,
            stable_declaration: Some(declaration),
            source_file: Some(self.file_index),
            source_member: Some(source),
            source_receiver: receiver,
            package: TypeName::ROOT,
            contract: None,
            plugin_expression: None,
        };
        Some((
            owner_name,
            crate::module_symbols::source_member_function(
                &function.name,
                &signature,
                receiver,
                owner_name,
                owner_is_interface,
            ),
        ))
    }

    pub(super) fn begin_registered_local_method(
        &mut self,
        source: crate::libraries::SourceMember,
    ) -> Option<crate::fir::DeclarationId> {
        let declaration = self.active_source_member_declaration(source)?;
        self.local_method_dependencies
            .contains_key(&declaration)
            .then(|| {
                self.checking_local_method_dependencies.insert(declaration);
                let diagnostics = self.diags.diags.len();
                self.checked_local_method_dependencies
                    .begin(declaration, diagnostics);
                declaration
            })
    }

    pub(super) fn finish_registered_local_method(
        &mut self,
        declaration: crate::fir::DeclarationId,
    ) {
        self.checking_local_method_dependencies.remove(&declaration);
        if self.postponed_call_constraints.is_empty() {
            self.checked_local_method_dependencies.complete(
                declaration,
                &mut self.diags.diags,
                self.discover_anonymous_captures,
            );
        }
    }

    /// Whether the ordinary stream may skip `source` as already checked. The diagnostics a
    /// scratch check dropped for it are reported now.
    pub(super) fn registered_local_method_is_complete(
        &mut self,
        source: crate::libraries::SourceMember,
    ) -> bool {
        let Some(declaration) = self.active_source_member_declaration(source) else {
            return false;
        };
        if !self
            .checked_local_method_dependencies
            .contains(&declaration)
        {
            return false;
        }
        if let Some(diagnostics) = self
            .checked_local_method_dependencies
            .scratch_diagnostics
            .remove(&declaration)
        {
            self.diags.diags.extend(diagnostics);
        }
        true
    }

    /// Replace the `Pending` result of a selected body-local member extension with the one its
    /// body infers, checking that body now. `callee` is where a recursive inference is reported.
    pub(super) fn settle_member_extension_result(
        &mut self,
        scope: &CheckerScope<'_>,
        candidate: &mut super::MemberExtensionFunctionCandidate,
        callee: Span,
    ) {
        if !candidate.ret.mentions_pending() {
            return;
        }
        let inferred = match self.force_local_method_dependency(scope, candidate.stable_declaration)
        {
            LocalMethodDemand::Complete(Some(inferred)) => inferred,
            LocalMethodDemand::Recursive => {
                self.diags.error(callee, super::RECURSIVE_INFERENCE_MESSAGE);
                Ty::Error
            }
            LocalMethodDemand::Complete(None) => Ty::Error,
            LocalMethodDemand::NotScheduled => return,
        };
        candidate.ret = super::apply_inference_bindings(inferred, &candidate.bindings);
        candidate.physical_ret = inferred;
        if let Some(generic) = candidate.generic_sig.as_mut() {
            generic.ret = inferred;
        }
        if candidate.declared_ret.is_some_and(Ty::mentions_pending) {
            candidate.declared_ret = Some(inferred);
        }
    }

    /// Update the saved class properties on registered local method dependencies of `owner`
    /// after nested-class checking refines body-local property types.
    pub(super) fn refresh_local_method_dependency_properties(
        &mut self,
        owner: DeclId,
        properties: &[ScopedProperty],
    ) {
        for dependency in self.local_method_dependencies.values_mut() {
            if dependency.owner == owner {
                dependency.properties = properties.to_vec();
            }
        }
    }

    /// Force a later body-local member while its declaring class scope is still on the stack.
    /// The complete checker output is retained, so this is dependency scheduling within Pass 2,
    /// not a signature-only precheck and not an additional body pass.
    pub(super) fn force_local_method_dependency(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> LocalMethodDemand {
        let Some(declaration) = declaration else {
            return LocalMethodDemand::NotScheduled;
        };
        let Some(dependency) = self.local_method_dependencies.get(&declaration).cloned() else {
            return LocalMethodDemand::NotScheduled;
        };
        if self
            .checked_local_method_dependencies
            .contains(&declaration)
        {
            return LocalMethodDemand::Complete(
                self.checked_source_member_result(Some(dependency.source), Some(declaration)),
            );
        }
        if !self.checking_local_method_dependencies.insert(declaration) {
            return LocalMethodDemand::Recursive;
        }

        let (function, owner) = match self.file.decl(dependency.owner) {
            Decl::Class(class) => match class.methods.get(dependency.method) {
                Some(function) => (
                    function.clone(),
                    self.active_classifier_internal(dependency.owner, class),
                ),
                None => {
                    self.checking_local_method_dependencies.remove(&declaration);
                    return LocalMethodDemand::Complete(None);
                }
            },
            Decl::Fun(_) | Decl::Property(_) => {
                self.checking_local_method_dependencies.remove(&declaration);
                return LocalMethodDemand::Complete(None);
            }
        };
        let Some(owner) = owner else {
            self.checking_local_method_dependencies.remove(&declaration);
            return LocalMethodDemand::Complete(None);
        };
        let Some(class_scope) = scope.ancestors().find(|candidate| {
            matches!(candidate.kind(), ScopeKind::Class { ty, .. } if ty.obj_internal() == Some(owner))
        }) else {
            self.checking_local_method_dependencies.remove(&declaration);
            return LocalMethodDemand::Complete(None);
        };

        crate::trace_compiler!(
            "resolve",
            "force local method dependency declaration={declaration:?}",
        );
        let saved_body = self.take_body_state(false);
        let saved_this_labels =
            std::mem::replace(&mut self.this_labels, dependency.this_labels.clone());
        let saved_extension_receiver_labels = std::mem::replace(
            &mut self.extension_receiver_labels,
            dependency.extension_receiver_labels.clone(),
        );
        self.lexical_class_context = dependency.lexical_class_context.clone();
        self.exact_anonymous_class_roots = dependency.exact_anonymous_class_roots.clone();
        self.static_companion_this = dependency.static_companion_this.clone();
        self.static_singleton_this = dependency.static_singleton_this.clone();
        self.this_extension_receiver = dependency.this_extension_receiver;

        let diagnostics = self.diags.diags.len();
        self.checked_local_method_dependencies
            .begin(declaration, diagnostics);
        self.check_method(
            class_scope,
            &function,
            &dependency.properties,
            Some(dependency.source),
            Some(declaration),
        );

        self.this_labels = saved_this_labels;
        self.extension_receiver_labels = saved_extension_receiver_labels;
        self.restore_body_state(saved_body);
        self.checking_local_method_dependencies.remove(&declaration);
        self.checked_local_method_dependencies.complete(
            declaration,
            &mut self.diags.diags,
            self.discover_anonymous_captures,
        );
        LocalMethodDemand::Complete(
            self.checked_source_member_result(Some(dependency.source), Some(declaration)),
        )
    }
}
