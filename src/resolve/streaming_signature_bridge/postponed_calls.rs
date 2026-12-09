//! Candidate projection for builder-inference calls inside contextual function literals.
//!
//! The compact graph owns only the active constraint variables. Candidate collection, argument
//! mapping, overload selection, and generic inference remain in `SymbolResolver`; this adapter
//! substitutes constraints learned from typed arguments into each candidate before invoking that
//! ordinary selector, then exposes only the selected declaration's constraints for commitment.

use super::*;
use crate::types::{collect_type_parameters, TyKind};

pub(super) struct PostponedCallableFamily {
    callables: crate::libraries::Callables,
    arguments: Vec<crate::symbol_resolver::CallArgKind>,
    bindings: Vec<(
        crate::libraries::FunctionInfo,
        crate::symbol_resolver::GSigBinds,
    )>,
}

#[derive(Clone, Copy)]
pub(super) struct PostponedReceiverCall<'a, 'source> {
    pub(super) scope: crate::fir::SignatureScope,
    pub(super) receiver: Ty,
    pub(super) spelling: &'a str,
    pub(super) arguments: &'a [crate::fir::SigCallArgumentProbe<'source>],
    pub(super) type_arguments: &'a [Ty],
    pub(super) trailing_lambda: bool,
}

impl PostponedCallableFamily {
    pub(super) fn callables(&self) -> &crate::libraries::Callables {
        &self.callables
    }

    pub(super) fn arguments(&self) -> &[crate::symbol_resolver::CallArgKind] {
        &self.arguments
    }

    pub(super) fn selected_bindings(
        &self,
        selected: &crate::libraries::FunctionInfo,
    ) -> crate::symbol_resolver::GSigBinds {
        self.bindings
            .iter()
            .find(|(candidate, _)| same_callable(candidate, selected))
            .map(|(_, bindings)| bindings.clone())
            .unwrap_or_default()
    }
}

fn same_callable(
    left: &crate::libraries::FunctionInfo,
    right: &crate::libraries::FunctionInfo,
) -> bool {
    left.stable_declaration == right.stable_declaration
        && left.source_member == right.source_member
        && left.source_key == right.source_key
        && left.callable.owner == right.callable.owner
        && left.callable.name == right.callable.name
        && left.callable.descriptor == right.callable.descriptor
}

fn merge_active_constraints(
    source: &dyn crate::symbol_source::SymbolSource,
    bindings: &mut crate::symbol_resolver::GSigBinds,
    constraints: crate::symbol_resolver::AssignabilityConstraints,
    active: &crate::fx_hash::HashSet<&str>,
) {
    let inferred = constraints
        .lower
        .into_iter()
        .chain(constraints.upper.into_iter().flat_map(|(formal, bounds)| {
            bounds
                .into_iter()
                .map(move |bound| (crate::types::TyParamName::from(&formal), bound))
        }));
    for (formal, actual) in inferred {
        if active.contains(formal.as_str()) {
            bindings
                .entry(formal)
                .and_modify(|known| {
                    *known = crate::symbol_resolver::merge_inferred_ty_from_symbols(
                        Some(source),
                        *known,
                        actual,
                    )
                })
                .or_insert(actual);
        }
    }
}

/// Whether argument probing still needs candidate parameters to materialize a postponed value.
/// Ordinary typed arguments are complete and final selection owns their applicability; a typed
/// contextual call is provisional and must receive the selected parameter before re-evaluation.
pub(super) fn call_expectation_lookup_required(
    arguments: &[crate::fir::SigCallArgumentProbe<'_>],
    refresh_typed_postponed: bool,
    allow_direct_contextual_call: bool,
) -> bool {
    refresh_typed_postponed
        || arguments.iter().any(|argument| match argument {
            crate::fir::SigCallArgumentProbe::Typed(argument) => {
                argument.wrapped_contextual_call
                    || (allow_direct_contextual_call && argument.contextual_call)
            }
            crate::fir::SigCallArgumentProbe::PostponedLambda { .. }
            | crate::fir::SigCallArgumentProbe::PostponedCallableReference { .. } => true,
        })
}

impl ProductionSignatureSemantics<'_> {
    pub(super) fn common_postponed_parameters(
        &self,
        resolver: &crate::symbol_resolver::SymbolResolver<'_>,
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        shapes: Vec<Vec<Ty>>,
    ) -> Option<Vec<Ty>> {
        if shapes.is_empty() || shapes.iter().any(|shape| shape.len() != arguments.len()) {
            return None;
        }
        let mut common = Vec::with_capacity(arguments.len());
        for (index, argument) in arguments.iter().enumerate() {
            if let crate::fir::SigCallArgumentProbe::Typed(argument) = argument {
                // A nested generic call takes the parameter every shape agrees on as its
                // expectation (`s returns emptyList()` against `returns(v: List<String>)`); an
                // ordinary typed argument constrains nothing here.
                let shared = argument
                    .contextual_call
                    .then(|| shapes.first().map(|shape| shape[index]))
                    .flatten()
                    .filter(|first| shapes.iter().all(|shape| shape[index] == *first))
                    .filter(|parameter| !parameter.mentions_ty_param());
                common.push(shared.unwrap_or_else(|| Ty::obj("kotlin/Any")));
                continue;
            }
            let functions = shapes
                .iter()
                .map(|shape| resolver.functional_expectation(shape[index]))
                .collect::<Option<Vec<_>>>()?;
            let TyKind::Fun(first) = functions.first()?.non_null().kind() else {
                return None;
            };
            let same_inputs = functions.iter().all(|function| {
                matches!(function.non_null().kind(), TyKind::Fun(signature)
                    if signature.params == first.params
                        && signature.context_count == first.context_count
                        && signature.has_receiver == first.has_receiver
                        && signature.suspend == first.suspend)
            });
            if !same_inputs {
                return None;
            }
            let same_result = functions.iter().all(
                |function| matches!(function.non_null().kind(), TyKind::Fun(signature) if signature.ret == first.ret),
            );
            if !same_result
                && matches!(
                    argument,
                    crate::fir::SigCallArgumentProbe::PostponedCallableReference { .. }
                )
            {
                return None;
            }
            let result = if same_result {
                first.ret
            } else {
                Ty::ty_param(
                    "\0sig:common-lambda-result",
                    Ty::nullable(Ty::obj("kotlin/Any")),
                )
            };
            common.push(first.with_components(first.params.clone(), result));
        }
        Some(common)
    }

    /// Resolve the contextual parameter shape of one receiver-callable family.
    ///
    /// Most families share one declaration-slot mapping, so selection can operate on one mapped
    /// argument vector. When overloads place a source argument in different declaration slots, map
    /// and specialize each candidate independently, project its parameters back into source order,
    /// and retain only expectations common to every applicable candidate. No positional retry is
    /// valid here: source order is an output of declaration-owned mapping, not a substitute for it.
    pub(super) fn receiver_family_postponed_parameters(
        &self,
        resolver: &crate::symbol_resolver::SymbolResolver<'_>,
        callables: crate::libraries::Callables,
        call: PostponedReceiverCall<'_, '_>,
    ) -> Option<(Vec<Ty>, Vec<Option<usize>>)> {
        let PostponedReceiverCall {
            scope,
            receiver,
            spelling,
            arguments,
            type_arguments,
            trailing_lambda,
        } = call;
        // Argument mapping is candidate-owned: a sibling whose own parameters cannot consume the
        // written arguments (a required parameter the call omits) must not join the family, or an
        // omitted slot makes it look as applicable as the overload that defaults it.
        let callables = {
            let names = arguments
                .iter()
                .map(|argument| match argument {
                    crate::fir::SigCallArgumentProbe::Typed(argument) => {
                        argument.name.map(str::to_owned)
                    }
                    crate::fir::SigCallArgumentProbe::PostponedLambda { name, .. }
                    | crate::fir::SigCallArgumentProbe::PostponedCallableReference {
                        name, ..
                    } => name.map(str::to_owned),
                })
                .collect::<Vec<_>>();
            let (mut functions, properties) = callables.into_parts();
            functions.overloads = Self::structurally_applicable_call_candidates(
                std::mem::take(&mut functions.overloads),
                &names,
                arguments.len(),
                trailing_lambda,
            );
            crate::libraries::Callables::from_parts(functions, properties)
        };
        let (parameters, slots) = if let Some((kinds, slots)) =
            Self::probe_call_arguments(callables.functions(), arguments, trailing_lambda)
        {
            let projected = self.project_postponed_callables(
                scope,
                receiver,
                callables,
                crate::symbol_resolver::FamilyArguments::Shared(&kinds),
            );
            use crate::symbol_resolver::CandidateSelection;
            let all_typed = arguments
                .iter()
                .all(crate::fir::SigCallArgumentProbe::is_typed);
            let parameters = match resolver.select_receiver_function_with_params_tracking(
                receiver,
                spelling,
                crate::symbol_resolver::FamilyArguments::Shared(projected.arguments()),
                type_arguments,
                projected.callables(),
                None,
            ) {
                CandidateSelection::Selected((_, parameters, _)) => parameters,
                // Typed arguments need no shape: an ambiguous family leaves a nested call open.
                CandidateSelection::Ambiguous if all_typed => return Some(Default::default()),
                _ => self.common_postponed_parameters(
                    resolver,
                    arguments,
                    resolver.receiver_function_parameter_shapes(
                        receiver,
                        projected.arguments(),
                        type_arguments,
                        projected.callables(),
                    ),
                )?,
            };
            (parameters, slots)
        } else {
            let parameters =
                self.common_candidate_mapped_parameters(resolver, callables.functions(), call)?;
            let slots = (0..arguments.len()).map(Some).collect();
            (parameters, slots)
        };
        let parameters = parameters
            .into_iter()
            .map(|parameter| {
                resolver
                    .functional_expectation(parameter)
                    .unwrap_or(parameter)
            })
            .collect();
        Some((parameters, slots))
    }

    fn common_candidate_mapped_parameters(
        &self,
        resolver: &crate::symbol_resolver::SymbolResolver<'_>,
        candidates: &[crate::libraries::FunctionInfo],
        call: PostponedReceiverCall<'_, '_>,
    ) -> Option<Vec<Ty>> {
        let PostponedReceiverCall {
            scope,
            receiver,
            spelling,
            arguments,
            type_arguments,
            trailing_lambda,
        } = call;
        if arguments.iter().any(|argument| {
            matches!(
                argument,
                crate::fir::SigCallArgumentProbe::PostponedLambda { spread: true, .. }
                    | crate::fir::SigCallArgumentProbe::PostponedCallableReference {
                        spread: true,
                        ..
                    }
            )
        }) {
            return None;
        }
        let names = arguments
            .iter()
            .map(|argument| match argument {
                crate::fir::SigCallArgumentProbe::Typed(argument) => {
                    argument.name.map(str::to_owned)
                }
                crate::fir::SigCallArgumentProbe::PostponedLambda { name, .. }
                | crate::fir::SigCallArgumentProbe::PostponedCallableReference { name, .. } => {
                    name.map(str::to_owned)
                }
            })
            .collect::<Vec<_>>();
        let extra_admitted = |first: usize, extra: usize| {
            Self::same_vararg_element_probe(&arguments[first], &arguments[extra])
        };
        let mapped = candidates
            .iter()
            .filter_map(|candidate| {
                let slots = Self::candidate_call_slots(
                    candidate,
                    &names,
                    arguments.len(),
                    trailing_lambda,
                    &extra_admitted,
                )?;
                Some((candidate, slots))
            })
            .collect::<Vec<_>>();
        if mapped.is_empty() {
            return None;
        }
        let shapes = mapped
            .into_iter()
            .map(|(candidate, slots)| {
                crate::trace_compiler!(
                    "signature",
                    "candidate-mapped expectation {spelling} receiver={receiver:?} slots={slots:?} candidate={}{}",
                    candidate.callable.name,
                    candidate.callable.descriptor,
                );
                let kinds = slots
                    .iter()
                    .map(|source| {
                        source
                            .and_then(|source| arguments.get(source))
                            .map(Self::probe_argument_kind)
                            .unwrap_or(crate::symbol_resolver::CallArgKind::OmittedDefault)
                    })
                    .collect::<Vec<_>>();
                let callables =
                    crate::libraries::Callables::Functions(crate::libraries::FunctionSet {
                        overloads: vec![candidate.clone()],
                    });
                let projected =
                    self.project_postponed_callables(
                        scope,
                        receiver,
                        callables,
                        crate::symbol_resolver::FamilyArguments::Shared(&kinds),
                    );
                let parameters = match resolver.select_receiver_function_with_params(
                    receiver,
                    spelling,
                    projected.arguments(),
                    type_arguments,
                    projected.callables(),
                ) {
                    Some((_, parameters)) => parameters,
                    None => {
                        let mut shapes = resolver.receiver_function_parameter_shapes(
                            receiver,
                            projected.arguments(),
                            type_arguments,
                            projected.callables(),
                        );
                        match shapes.len() {
                            0 => return Some(None), // the arguments contradict it: no shape
                            1 => shapes.remove(0),
                            _ => return None,
                        }
                    }
                };
                let mut source_parameters = vec![Ty::obj("kotlin/Any"); arguments.len()];
                let mut assigned = vec![false; arguments.len()];
                for (parameter, source) in slots.iter().enumerate() {
                    let Some(source) = *source else {
                        continue;
                    };
                    source_parameters[source] = *parameters.get(parameter)?;
                    assigned[source] = true;
                }
                if let Some(vararg) = candidate.call_sig.vararg_index {
                    let parameter = *parameters.get(vararg)?;
                    for (source, assigned) in assigned.iter_mut().enumerate() {
                        if !*assigned {
                            source_parameters[source] = parameter;
                            *assigned = true;
                        }
                    }
                }
                crate::trace_compiler!(
                    "signature",
                    "candidate-mapped expectation {spelling} source_parameters={source_parameters:?}",
                );
                assigned
                    .iter()
                    .all(|assigned| *assigned)
                    .then_some(Some(source_parameters))
            })
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        crate::trace_compiler!(
            "signature",
            "candidate-mapped expectation {spelling} common-shape candidates={}",
            shapes.len(),
        );
        self.common_postponed_parameters(resolver, arguments, shapes)
    }

    pub(super) fn project_postponed_callables(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        callables: crate::libraries::Callables,
        arguments: crate::symbol_resolver::FamilyArguments<'_>,
    ) -> PostponedCallableFamily {
        // Each declaration is projected against its own arguments, in its parameter order.
        let (source_arguments, calls) = match arguments {
            crate::symbol_resolver::FamilyArguments::Shared(arguments) => (arguments, None),
            crate::symbol_resolver::FamilyArguments::PerCandidate { calls, source } => {
                (source, Some(calls))
            }
        };
        let constraint_frame = self.active_scoped_constraint_frame(scope.owner);
        let mut active = crate::fx_hash::HashSet::default();
        if let Some(inputs) = constraint_frame.and_then(|(owner, index)| {
            self.scoped_frames
                .inputs
                .borrow()
                .get(&owner)
                .and_then(|stack| stack.get(index))
                .cloned()
        }) {
            for input in inputs {
                collect_type_parameters(input, &mut active);
            }
        }
        if active.is_empty() {
            return PostponedCallableFamily {
                callables,
                arguments: source_arguments.to_vec(),
                bindings: Vec::new(),
            };
        }
        let known = constraint_frame
            .and_then(|(owner, index)| {
                self.scoped_frames
                    .active
                    .borrow()
                    .get(&owner)
                    .and_then(|stack| stack.get(index))
                    .cloned()
            })
            .unwrap_or_default();
        let (mut functions, properties) = callables.into_parts();
        let mut recorded = Vec::new();
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        for (index, candidate) in functions.overloads.iter_mut().enumerate() {
            let arguments = calls.map_or(source_arguments, |calls| calls[index].args.as_slice());
            let Some(mut signature) = candidate.generic_sig.clone() else {
                // A non-generic extension's receiver still constrains the active variables that
                // the actual receiver mentions (`Buildee<UserKlass>.f()` on `Buildee<FT>`).
                if let Some(declared_receiver) = candidate.receiver {
                    let mut bindings = crate::symbol_resolver::GSigBinds::default();
                    let constraints =
                        crate::symbol_resolver::collect_assignability_constraints_from_symbols(
                            &source,
                            declared_receiver,
                            receiver,
                        );
                    merge_active_constraints(&source, &mut bindings, constraints, &active);
                    recorded.push((candidate.clone(), bindings));
                }
                continue;
            };
            let mut bindings = crate::symbol_resolver::GSigBinds::default();
            // Active builder variables normally remain lower constraints: seeding every known
            // value here would let the first nested call reject a later sibling before PCLA sees
            // the complete set. A result-only nested call is different. It has no input evidence
            // of its own (`emptyMap()`), so the already-known enclosing expectation is the only
            // fact that can complete it. Seed exactly the declaration variables used by those
            // parameter positions and leave every ordinary argument unconstrained.
            let value_parameter_start = candidate.context_count.min(signature.params.len());
            for (parameter, argument) in signature.params[value_parameter_start..]
                .iter()
                .zip(arguments)
            {
                if !argument.is_expected_type_callable() || argument.result_is_input_constrained() {
                    continue;
                }
                let mut contextual = crate::fx_hash::HashSet::default();
                collect_type_parameters(*parameter, &mut contextual);
                for formal in contextual {
                    if let Some(value) = known.get(formal).copied() {
                        bindings.insert(crate::types::TyParamName::new(formal), value);
                    }
                }
            }
            let declared_receiver = signature.receiver.or(candidate.receiver);
            if let Some(declared_receiver) = declared_receiver {
                crate::symbol_resolver::unify_inferred_ty_with_source(
                    &source,
                    declared_receiver,
                    receiver,
                    &mut bindings,
                );
            }
            for (parameter, argument) in signature.params[value_parameter_start..]
                .iter()
                .copied()
                .zip(arguments)
            {
                if argument.is_omitted_default()
                    || (argument.is_lambda_literal() && !argument.contributes_type_to_inference())
                {
                    continue;
                }
                let parameter = crate::symbol_resolver::ty_subst_keep_unbound(parameter, &bindings);
                crate::symbol_resolver::unify_inferred_ty_with_source(
                    &source,
                    parameter,
                    argument.type_for(parameter),
                    &mut bindings,
                );
                let constraints =
                    crate::symbol_resolver::collect_assignability_constraints_from_symbols(
                        &source,
                        parameter,
                        argument.type_for(parameter),
                    );
                merge_active_constraints(&source, &mut bindings, constraints, &active);
            }
            if let Some(declared_receiver) = declared_receiver {
                let expected_receiver =
                    crate::symbol_resolver::ty_subst_keep_unbound(declared_receiver, &bindings);
                let constraints =
                    crate::symbol_resolver::collect_assignability_constraints_from_symbols(
                        &source,
                        expected_receiver,
                        receiver,
                    );
                merge_active_constraints(&source, &mut bindings, constraints, &active);
            }
            let committed = bindings
                .iter()
                .filter(|(formal, _)| active.contains(formal.as_str()))
                .map(|(formal, ty)| (*formal, *ty))
                .collect();

            signature.receiver = signature
                .receiver
                .map(|receiver| crate::symbol_resolver::ty_subst_keep_unbound(receiver, &bindings));
            for parameter in &mut signature.params {
                *parameter = crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &bindings);
            }
            signature.ret = crate::symbol_resolver::ty_subst_keep_unbound(signature.ret, &bindings);
            for bounds in &mut signature.formal_bounds {
                for bound in bounds {
                    *bound = crate::symbol_resolver::ty_subst_keep_unbound(*bound, &bindings);
                }
            }
            candidate.receiver = candidate
                .receiver
                .map(|receiver| crate::symbol_resolver::ty_subst_keep_unbound(receiver, &bindings));
            candidate.generic_sig = Some(signature);
            recorded.push((candidate.clone(), committed));
        }
        PostponedCallableFamily {
            callables: crate::libraries::Callables::from_parts(functions, properties),
            arguments: source_arguments.to_vec(),
            bindings: recorded,
        }
    }

    /// Project the selected callable's parameter types back onto postponed source arguments. An
    /// explicit fixed-point refresh also projects callable shapes onto materialized arguments; the
    /// evaluator retains which of those arguments were originally postponed. The shared argument
    /// mapper owns named/default/trailing-lambda placement; this inversion only preserves the
    /// many-source-arguments-to-one-vararg relationship which a parameter-slot vector cannot
    /// represent. Positional vararg arguments expect the element type, while named/spread arguments
    /// expect the declared array type.
    pub(super) fn postponed_expectations(
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        slots: &[Option<usize>],
        parameters: &[Ty],
        refresh_typed_postponed: bool,
    ) -> Box<[Option<crate::fir::ResolvedTy>]> {
        let mut expectations = vec![None; arguments.len()];
        for (slot, source) in slots.iter().enumerate() {
            let Some(source) = *source else {
                continue;
            };
            let contextual_call = matches!(
                arguments.get(source),
                Some(crate::fir::SigCallArgumentProbe::Typed(argument))
                    if argument.contextual_call
            );
            let postponed_callable = matches!(
                arguments.get(source),
                Some(
                    crate::fir::SigCallArgumentProbe::PostponedLambda { .. }
                        | crate::fir::SigCallArgumentProbe::PostponedCallableReference { .. },
                )
            );
            let typed_refresh = refresh_typed_postponed
                && arguments
                    .get(source)
                    .is_some_and(crate::fir::SigCallArgumentProbe::is_typed);
            if contextual_call || postponed_callable || typed_refresh {
                expectations[source] = parameters.get(slot).copied().and_then(|parameter| {
                    (contextual_call || parameter.non_null().is_fun())
                        .then(|| crate::fir::ResolvedTy::new(parameter).ok())
                        .flatten()
                });
            }
        }
        expectations.into_boxed_slice()
    }

    /// Normalize selected declaration parameters into the callable shapes used to materialize
    /// postponed lambdas and references. Package, top-level, classifier, and receiver expectation
    /// paths all consume this operation; none may independently reinterpret SAMs or lambda receiver
    /// metadata.
    pub(super) fn functional_parameter_shapes(
        resolver: &crate::symbol_resolver::SymbolResolver<'_>,
        selected: &crate::libraries::FunctionInfo,
        parameters: impl IntoIterator<Item = Ty>,
    ) -> Vec<Ty> {
        parameters
            .into_iter()
            .enumerate()
            .map(|(parameter_index, parameter)| {
                let expectation = resolver
                    .functional_expectation(parameter)
                    .unwrap_or(parameter);
                let TyKind::Fun(signature) = expectation.non_null().kind() else {
                    return expectation;
                };
                let has_receiver = selected
                    .call_sig
                    .lambda_receiver_params
                    .get(parameter_index)
                    .copied()
                    .unwrap_or(false);
                let context_count = selected
                    .call_sig
                    .lambda_context_counts
                    .get(parameter_index)
                    .copied()
                    .unwrap_or(signature.context_count);
                Ty::fun_with_shape(
                    signature.params.clone(),
                    signature.ret,
                    context_count,
                    has_receiver || signature.has_receiver,
                    signature.suspend,
                )
            })
            .collect()
    }

    /// Commit the constraint `actual <: expected` puts on the active postponed variables `actual`
    /// mentions: a selected extension property's declared receiver read on `Buildee<FT>`, or the
    /// `Unit` result a lambda's discarded tail relates to.
    pub(super) fn commit_postponed_assignability(
        &self,
        scope: crate::fir::SignatureScope,
        expected: Option<Ty>,
        actual: Ty,
    ) {
        let Some(expected) = expected else {
            return;
        };
        let variables = self.active_postponed_type_variables(scope);
        if !crate::types::ty_mentions_param(actual, &variables) {
            return;
        }
        let active = variables.iter().map(|variable| variable.as_str()).collect();
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let constraints = crate::symbol_resolver::collect_assignability_constraints_from_symbols(
            &source, expected, actual,
        );
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        merge_active_constraints(&source, &mut bindings, constraints, &active);
        self.commit_postponed_bindings(scope, bindings);
    }

    /// The type variables of the postponed call whose lambda `scope` is analyzed inside.
    pub(super) fn active_postponed_type_variables(
        &self,
        scope: crate::fir::SignatureScope,
    ) -> Vec<crate::types::TyParamName> {
        let mut active = crate::fx_hash::HashSet::default();
        if let Some(inputs) =
            self.active_scoped_constraint_frame(scope.owner)
                .and_then(|(owner, index)| {
                    self.scoped_frames
                        .inputs
                        .borrow()
                        .get(&owner)
                        .and_then(|stack| stack.get(index))
                        .cloned()
                })
        {
            for input in inputs {
                collect_type_parameters(input, &mut active);
            }
        }
        active
            .into_iter()
            .map(crate::types::TyParamName::new)
            .collect()
    }

    pub(super) fn commit_postponed_bindings(
        &self,
        scope: crate::fir::SignatureScope,
        bindings: crate::symbol_resolver::GSigBinds,
    ) {
        if bindings.is_empty() {
            return;
        }
        let Some((constraint_owner, constraint_index)) =
            self.active_scoped_constraint_frame(scope.owner)
        else {
            return;
        };
        let mut constraints = self.scoped_frames.active.borrow_mut();
        let Some(active) = constraints
            .get_mut(&constraint_owner)
            .and_then(|stack| stack.get_mut(constraint_index))
        else {
            return;
        };
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        ProductionSignatureSemantics::merge_scoped_constraints_from_symbols(
            &source, active, bindings,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::call_expectation_lookup_required;
    use crate::fir::{OriginId, ResolvedSigCallArgument, ResolvedTy, SigCallArgumentProbe};
    use crate::types::Ty;

    fn typed(
        contextual_call: bool,
        wrapped_contextual_call: bool,
    ) -> SigCallArgumentProbe<'static> {
        SigCallArgumentProbe::Typed(ResolvedSigCallArgument {
            ty: ResolvedTy::new(Ty::Int).expect("Int is publishable"),
            origin: OriginId::from_raw(1),
            name: None,
            spread: false,
            integer_literal: None,
            lambda: false,
            trailing_lambda: false,
            contextual_call,
            wrapped_contextual_call,
        })
    }

    #[test]
    fn ordinary_typed_arguments_keep_expectation_lookup_one_shot() {
        assert!(!call_expectation_lookup_required(
            &[typed(false, false)],
            false,
            false,
        ));
        assert!(call_expectation_lookup_required(
            &[typed(false, false)],
            true,
            false,
        ));
    }

    #[test]
    fn direct_contextual_calls_retain_the_enclosing_call_shape_boundary() {
        assert!(!call_expectation_lookup_required(
            &[typed(true, false)],
            false,
            false,
        ));
        assert!(call_expectation_lookup_required(
            &[typed(true, false)],
            false,
            true,
        ));
    }

    #[test]
    fn a_wrapped_contextual_call_requests_an_unqualified_selected_parameter() {
        assert!(call_expectation_lookup_required(
            &[typed(true, true)],
            false,
            false,
        ));
    }
}
