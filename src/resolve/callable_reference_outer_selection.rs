//! The outer call shape a callable-reference argument is resolved against.
//!
//! A reference argument needs its expected function type before its own overload family can be
//! selected, so the call's candidate is chosen first from the ordinary arguments. That choice walks
//! the same scope tower as the final selection. A lambda needs the same walk when the candidate is
//! a local extension, which no other shaping step reaches.

use super::*;

impl Checker<'_> {
    /// Select the outer source call shape before contextually checking callable-reference arguments.
    /// Ordinary syntax/arity/non-reference argument scoring runs first; the selected signature then
    /// supplies the expected callable type to the single callable-reference resolver.
    /// `local_extensions_only` answers only when a local extension wins the walk, for a call
    /// whose lambdas every other candidate shapes elsewhere.
    pub(super) fn select_callable_ref_outer_signature(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        name: &str,
        slots: ArgSlots<'_>,
        (expected_result, local_extensions_only): (Option<Ty>, bool),
    ) -> Option<(
        Signature,
        crate::symbol_resolver::GSigBinds,
        crate::fx_hash::HashSet<crate::types::TyParamName>,
    )> {
        let ArgSlots {
            args,
            partial_arg_tys: partial,
            arg_names,
            trailing_lambda,
        } = slots;
        let explicit_type_arguments = self
            .file
            .call_type_args
            .get(&call.0)
            .map(|syntax| syntax.arguments.clone())
            .unwrap_or_default()
            .iter()
            .map(|argument| self.type_ref_ty(scope, argument))
            .collect::<Vec<_>>();
        let select_level = |signatures: Vec<Signature>, receiver: Option<Ty>| {
            let mut candidates = Vec::new();
            for signature in signatures {
                crate::trace_compiler!(
                    "resolve",
                    "callable-reference outer candidate name={name} declaration={:?} params={:?} generic={:?}",
                    signature.stable_declaration,
                    signature.params,
                    signature.generic_sig,
                );
                let call_sig = signature.call_sig();
                let Some(argument_parameters) = call_argument_parameter_indices(
                    args.len(),
                    signature.params.len(),
                    arg_names,
                    trailing_lambda,
                    &call_sig,
                ) else {
                    continue;
                };

                let mut bindings = crate::symbol_resolver::GSigBinds::default();
                let semantic_params = if let Some(generic) = signature.generic_sig.as_ref() {
                    bindings = crate::symbol_resolver::seeded_gsig_binds(
                        generic,
                        &explicit_type_arguments,
                    );
                    // An extension's own formals are first constrained by the receiver it is
                    // called on, exactly as the final selection binds them.
                    if let Some((declared, actual)) = generic.receiver.zip(receiver) {
                        let mut inferred = crate::symbol_resolver::GSigBinds::default();
                        crate::symbol_resolver::unify_receiver_from_symbols(
                            &self.fed_source(),
                            declared,
                            actual,
                            &mut inferred,
                        );
                        crate::symbol_resolver::merge_generic_bindings(
                            generic,
                            explicit_type_arguments.len(),
                            &mut bindings,
                            inferred,
                        );
                    }
                    let inferred = crate::symbol_resolver::infer_generic_bindings(
                        generic,
                        argument_parameters
                            .iter()
                            .copied()
                            .zip(partial.iter().copied())
                            .enumerate()
                            .filter_map(|(source, (parameter, actual))| {
                                let actual = actual?;
                                let declared = *generic.params.get(parameter)?;
                                // Integer literals are soft constraints until the surrounding
                                // callable reference has been resolved. In
                                // `choose(0, ::takesByte)`, binding `T = Int` here prevents the
                                // reference from contributing the stronger `T = Byte` constraint,
                                // even though the literal is contextually admissible as `Byte`.
                                // Final call scoring still sees the literal expression and records
                                // its selected conversion after all constraints are known.
                                if ty_mentions_param(declared, &generic.formals)
                                    && args.get(source).is_some_and(|argument| {
                                        folded_integer_literal(self.file, *argument).is_some()
                                    })
                                {
                                    return None;
                                }
                                Some((parameter, actual))
                            }),
                    );
                    crate::symbol_resolver::merge_generic_bindings(
                        generic,
                        explicit_type_arguments.len(),
                        &mut bindings,
                        inferred,
                    );
                    if let Some(expected) = expected_result {
                        if let Some(inferred) =
                            crate::symbol_resolver::infer_generic_return_bindings(
                                generic,
                                expected,
                                |actual, bound| self.receiver_is_assignable(actual, bound),
                            )
                        {
                            crate::symbol_resolver::merge_generic_bindings(
                                generic,
                                explicit_type_arguments.len(),
                                &mut bindings,
                                inferred,
                            );
                        }
                    }
                    if !crate::symbol_resolver::generic_bindings_satisfy_bounds(
                        generic,
                        &bindings,
                        |actual, bound| self.generic_bound_admits(actual, bound),
                    ) {
                        continue;
                    }
                    generic
                        .params
                        .iter()
                        .map(|parameter| {
                            crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &bindings)
                        })
                        .collect::<Vec<_>>()
                } else {
                    signature.params.clone()
                };
                let Some(score) =
                    call_applicability::score(self, scope, &semantic_params, &call_sig, slots)
                else {
                    crate::trace_compiler!(
                        "resolve",
                        "callable-reference outer candidate rejected name={name} semantic_params={semantic_params:?} partial={partial:?}",
                    );
                    continue;
                };
                let low_priority_annotation =
                    crate::types::type_name("kotlin/internal/LowPriorityInOverloadResolution");
                candidates.push((
                    score.rank,
                    signature.annotations.contains(&low_priority_annotation),
                    signature,
                    bindings,
                ));
            }
            if candidates.iter().any(|(_, low_priority, ..)| !low_priority) {
                candidates.retain(|(_, low_priority, ..)| !*low_priority);
            }
            let best = candidates.iter().map(|candidate| candidate.0).max()?;
            crate::trace_compiler!(
                "resolve",
                "callable-reference outer selection name={name} candidates={} best={best:?}",
                candidates.len(),
            );
            let mut best_candidates = candidates
                .into_iter()
                .filter(|candidate| candidate.0 == best);
            let (_, _, signature, bindings) = best_candidates.next()?;
            if best_candidates.next().is_some() {
                return None;
            }
            let invariant_expected_result_constraints = expected_result
                .and_then(|expected| {
                    let source = self.fed_source();
                    crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                        &source,
                        signature.generic_sig.as_ref()?,
                        expected,
                        |actual, bound| self.receiver_is_assignable(actual, bound),
                    )
                    .map(|expected_bindings| {
                        crate::symbol_resolver::expected_result_equality_formals(
                            &source,
                            signature
                                .generic_sig
                                .as_ref()
                                .expect("generic result bindings"),
                            expected,
                            &expected_bindings,
                        )
                    })
                })
                .unwrap_or_default();
            crate::trace_compiler!(
                "resolve",
                "callable-reference outer selected name={name} bindings={bindings:?} invariant_expected_result_constraints={invariant_expected_result_constraints:?}",
            );
            Some((signature, bindings, invariant_expected_result_constraints))
        };

        // A level holds only what the written arguments apply to, so a declaration they rule out
        // neither ends the walk there nor outranks one that fits.
        let applies = |signature: &Signature, receiver: Ty| {
            select_level(vec![signature.clone()], Some(receiver)).is_some()
        };

        // Callable-reference arguments need an expected signature before their own resolution, but
        // that does not change the ordinary scope tower. Probe one candidate level at a time: each
        // implicit receiver's members, its local extensions, its member extensions, then the other
        // extensions applicable to it one scope level at a time, and only then package-level
        // callables. Every provider supplies the same `FunctionInfo` structure here.
        for receiver in self.implicit_receiver_types(scope) {
            let callables = self.stable_receiver_callables(receiver, name);
            let (members, extensions): (Vec<_>, Vec<_>) = callables
                .functions()
                .iter()
                .cloned()
                .partition(|function| function.kind == crate::libraries::FnKind::Member);
            if let Some(selected) = select_level(self.visible_signatures(&members), None) {
                return (!local_extensions_only).then_some(selected);
            }
            let local = self.local_extension_level(scope, name, receiver, &applies);
            if let Some(selected) = select_level(local, Some(receiver)) {
                return Some(selected);
            }
            let member_extensions =
                self.maximal_member_extension_signatures(scope, receiver, name, &applies);
            if let Some(selected) = select_level(member_extensions, Some(receiver)) {
                return (!local_extensions_only).then_some(selected);
            }
            for level in extensions.chunk_by(|left, right| {
                (left.scope_rung, left.scope_rank) == (right.scope_rung, right.scope_rank)
            }) {
                if let Some(selected) = select_level(self.visible_signatures(level), Some(receiver))
                {
                    return (!local_extensions_only).then_some(selected);
                }
            }
        }
        if local_extensions_only {
            return None;
        }
        // The level that owns the name is probed alone. This pre-selection is not the call's
        // applicability check, so a level it cannot pre-select is left to ordinary selection rather
        // than handed to a farther level.
        let top_level = self.resolver().owning_level_top_level_functions(name);
        select_level(self.visible_signatures(&top_level.overloads), None)
    }

    /// The members, extensions and top-level callables among `functions` the site can see.
    fn visible_signatures(&self, functions: &[crate::libraries::FunctionInfo]) -> Vec<Signature> {
        functions
            .iter()
            .filter(|function| self.source_callable_visible(function))
            .filter(|function| !self.hidden_implicit_member(function))
            .map(signature_from_resolved_function)
            .collect()
    }

    /// The local extensions of the nearest block that declares any the call applies to.
    fn local_extension_level(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        applies: &impl Fn(&Signature, Ty) -> bool,
    ) -> Vec<Signature> {
        let source = self.fed_source();
        self.lookup_local_fun_overload_rungs(scope, name)
            .into_iter()
            .map(|overloads| {
                overloads
                    .into_iter()
                    .map(|(_, signature)| signature)
                    .filter(|signature| {
                        signature.source_receiver.is_some()
                            && local_extension_applicability::applicable_local_extension_signature(
                                &source,
                                signature,
                                receiver,
                                |actual, bound| self.generic_bound_admits(actual, bound),
                                |actual, expected| self.receiver_is_assignable(actual, expected),
                            )
                            .is_some()
                            && applies(signature, receiver)
                    })
                    .collect::<Vec<_>>()
            })
            .find(|level| !level.is_empty())
            .unwrap_or_default()
    }

    /// The accessible member extensions of `receiver` the call applies to, ranked among
    /// themselves as an ordinary member-extension call ranks them.
    fn maximal_member_extension_signatures(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
        applies: &impl Fn(&Signature, Ty) -> bool,
    ) -> Vec<Signature> {
        let receivers = member_extension_selection::ordinary_dispatch_first(
            scope,
            self.implicit_receivers(scope),
        );
        let candidates = member_extension_function_shapes_in(
            &self.fed_source(),
            Some(&self.checked_local_methods),
            &receivers,
            (receiver, &self.postponed_type_variables_in(receiver)),
            name,
        )
        .into_iter()
        .filter(|shape| {
            // Accessible as the member it is, not as a file's extension.
            let candidate = &shape.diagnostic_candidate;
            self.receiver_callable_accessible(
                candidate.visibility,
                shape.owner,
                shape.dispatch_receiver.ty,
                candidate.callable.external_identity,
            )
        })
        .map(|shape| {
            let signature = signature_from_resolved_function(&shape.diagnostic_candidate);
            (shape.priority, signature)
        })
        .filter(|(_, signature)| applies(signature, receiver))
        .collect::<Vec<_>>();
        let maximal = member_extension_selection::maximal_member_extensions(
            self,
            &candidates,
            |(priority, _)| *priority,
        );
        maximal
            .into_iter()
            .map(|index| candidates[index].1.clone())
            .collect()
    }
}
