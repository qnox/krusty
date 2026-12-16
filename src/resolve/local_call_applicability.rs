//! Lexical callable admission through the shared syntax-aware applicability contract.

use super::*;

pub(super) struct ScoredLocalCall {
    pub(super) rank: (usize, std::cmp::Reverse<usize>, bool),
    pub(super) signature: Signature,
    pub(super) bindings: crate::symbol_resolver::GSigBinds,
}

pub(super) fn score(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    signature: &Signature,
    args: &[ExprId],
    arg_tys: &[Ty],
    arg_names: Option<&[Option<String>]>,
    trailing_lambda: bool,
) -> Option<ScoredLocalCall> {
    let context_count = signature.context_count.min(signature.params.len());
    let value_parameters = (context_count..signature.params.len()).collect::<Vec<_>>();
    let mut call_sig = signature.call_sig().select_parameters(&value_parameters);
    call_sig.required = signature.required.saturating_sub(context_count);
    let mapping = call_argument_parameter_indices(
        args.len(),
        value_parameters.len(),
        arg_names,
        trailing_lambda,
        &call_sig,
    )?;
    let (selected, bindings) = if let Some(generic) = signature.generic_sig.as_ref() {
        let source = checker.fed_source();
        let whole_arrays = named_whole_array_varargs(&mapping, arg_names, &call_sig);
        let mut bindings =
            crate::symbol_resolver::infer_generic_call_bindings_with_receiver_from_symbols(
                &source,
                generic,
                signature.source_receiver,
                mapping
                    .iter()
                    .copied()
                    .zip(args.iter().copied())
                    .zip(arg_tys.iter().copied())
                    .zip(whole_arrays)
                    .filter_map(|(((parameter, argument), actual), whole_array)| {
                        if !call_sig.parameter_contributes_to_inference(parameter) {
                            return None;
                        }
                        let parameter = parameter + context_count;
                        let declared = *generic.params.get(parameter)?;
                        let actual = checker.call_arg_kind_with_type(scope, argument, actual);
                        (!actual.is_expected_type_callable()).then(|| {
                            (
                                parameter,
                                actual.inference_type(&source, declared),
                                whole_array || checker.file.is_spread_arg(argument),
                            )
                        })
                    }),
                signature.vararg_index,
            );
        // Captured lexical formals already belong to the enclosing application. Only the
        // selected declaration's own formals may be inferred from this argument list.
        bindings.retain(|formal, _| generic.formals.contains(formal));
        if !crate::symbol_resolver::generic_bindings_satisfy_bounds(
            generic,
            &bindings,
            |actual, bound| checker.generic_bound_admits(actual, bound),
        ) {
            return None;
        }
        let selected = local_extension_applicability::specialize_local_signature(
            &source, signature, generic, &bindings,
        );
        (selected, bindings)
    } else {
        (signature.clone(), Default::default())
    };
    if let (Some(actual), Some(expected)) = (signature.source_receiver, selected.source_receiver) {
        if !checker.receiver_is_assignable(actual, expected) {
            return None;
        }
    }
    let partial_arg_tys = arg_tys.iter().copied().map(Some).collect::<Vec<_>>();
    let score = call_applicability::score(
        checker,
        scope,
        &selected.params[context_count..],
        &call_sig,
        call_applicability::ArgSlots {
            args,
            partial_arg_tys: &partial_arg_tys,
            arg_names,
            trailing_lambda,
        },
    )?;
    Some(ScoredLocalCall {
        rank: score.rank,
        signature: selected,
        bindings,
    })
}

/// Bound type arguments for a local function call in declaration-formal order.
pub(super) fn bound_local_type_arguments(
    signature: &Signature,
    bindings: &crate::symbol_resolver::GSigBinds,
) -> Box<[Ty]> {
    let Some(generic) = signature.generic_sig.as_ref() else {
        return Box::default();
    };
    generic
        .formals
        .iter()
        .filter_map(|formal| bindings.get(formal.as_str()).copied())
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

impl Checker<'_> {
    /// Specialize a directly called lexical/member local function and return its bound own type
    /// arguments in declaration-formal order.
    pub(super) fn specialize_direct_local_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        candidate_arg_tys: &Option<Vec<Ty>>,
        fname: &str,
        sig: &mut Signature,
    ) -> Box<[Ty]> {
        let Some(generic) = sig.generic_sig.clone() else {
            return Box::default();
        };
        let actuals = candidate_arg_tys.clone().unwrap_or_else(|| {
            args.iter()
                .map(|&argument| {
                    if let Expr::Lambda { params, body } = self.file.expr(argument).clone() {
                        self.expr_inner_lambda(scope, argument, None, params, body, Some(fname))
                    } else {
                        self.expr(scope, argument)
                    }
                })
                .collect()
        });
        let call_sig = sig.call_sig();
        let parameters = call_argument_parameter_indices(
            args.len(),
            generic.params.len(),
            self.file.call_arg_names.get(&call.0).map(Vec::as_slice),
            self.file.call_has_trailing_lambda.contains(&call.0),
            &call_sig,
        )
        .unwrap_or_else(|| (0..actuals.len()).collect());
        let explicit = self.resolved_explicit_type_args(scope, call);
        let mut bindings = crate::symbol_resolver::seeded_gsig_binds(&generic, &explicit);
        let inferred = crate::symbol_resolver::infer_generic_call_bindings(
            &generic,
            parameters
                .iter()
                .copied()
                .zip(actuals.iter().copied())
                // A constructed symbolic type is useful evidence (`Context<T>` can bind a
                // helper's `U`); concrete arguments take precedence before bare type-parameter
                // inputs are consulted below.
                .filter(|(_, actual)| !actual.is_ty_param())
                .map(|(parameter, actual)| (parameter, actual, false)),
            sig.vararg_index,
        );
        for (formal, actual) in inferred {
            bindings.entry(formal).or_insert(actual);
        }
        if generic
            .formals
            .iter()
            .any(|formal| !bindings.contains_key(formal.as_str()))
        {
            let symbolic = crate::symbol_resolver::infer_generic_call_bindings(
                &generic,
                parameters
                    .iter()
                    .copied()
                    .zip(actuals.iter().copied())
                    .filter(|(_, actual)| actual.is_ty_param())
                    .map(|(parameter, actual)| (parameter, actual, false)),
                sig.vararg_index,
            );
            for (formal, actual) in symbolic {
                bindings.entry(formal).or_insert(actual);
            }
        }
        apply_local_call_bindings(sig, &generic, &bindings)
    }

    /// Commit generic substitutions and resolved member metadata for a lexical member local call.
    pub(super) fn record_lexical_member_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        (args, candidate_arg_tys): (&[ExprId], Option<Vec<Ty>>),
        (receiver, owner, name, callee_receivers): (Ty, TypeName, &str, &[ImplicitReceiver]),
        (sig, type_arguments): (&Signature, &[Ty]),
    ) -> Ty {
        let arg_tys = candidate_arg_tys.unwrap_or_else(|| self.arg_tys(scope, args));
        self.expect_call_args_at(scope, &sig.params, sig.vararg_index, args, &arg_tys);
        if let Some(dispatch_receiver) = callee_receivers
            .iter()
            .find(|candidate| candidate.ty == receiver)
            .copied()
        {
            self.mark_implicit_receiver_selection(call, dispatch_receiver);
        }
        let call_sig = sig.call_sig();
        let inferred_arguments = sig
            .generic_sig
            .as_ref()
            .filter(|generic| type_arguments.len() == generic.formals.len())
            .map(|_| type_arguments.iter().copied().map(Some).collect());
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        let ret = self.commit_module_member_generic_call(
            call,
            super::intersection_inference::ModuleMemberGenericCall {
                signature: sig.generic_sig.as_ref(),
                inferred_arguments,
                explicit_type_args: &explicit_type_args,
                logical_arg_tys: &arg_tys,
                call_sig: &call_sig,
            },
            sig.ret,
        );
        self.resolved_calls.insert(
            call,
            ResolvedCall::Member(crate::symbol_resolver::ResolvedMember::from_member(
                receiver,
                crate::module_symbols::member_from_signature(name, sig, owner, false),
                ret,
                sig.projected_return_hazard,
                Origin::Module { facade: owner },
            )),
        );
        ret
    }

    /// Resolve a local call's leading context parameters and bind any open generic formals
    /// after value-argument specialization (`context(c: C) fun <C : Slot<X>> read(): X`).
    pub(super) fn resolve_local_call_context_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        ctx_count: usize,
        sig: &mut Signature,
        type_arguments: &mut Box<[Ty]>,
    ) -> Option<Vec<ResolvedContextArgument>> {
        let matched = self
            .select_context_arguments_with_types(scope, &sig.params[..ctx_count])
            .ok()?;
        let (sources, context_actual_types): (Vec<_>, Vec<_>) = matched.into_iter().unzip();
        *type_arguments = self.specialize_local_call_context_arguments(
            scope,
            call,
            &context_actual_types,
            sig,
            std::mem::take(type_arguments),
        );
        Some(sources)
    }

    /// Bind any generic formals left open after value-argument specialization using the selected
    /// implicit context arguments.
    fn specialize_local_call_context_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        context_actual_types: &[Ty],
        sig: &mut Signature,
        current_type_arguments: Box<[Ty]>,
    ) -> Box<[Ty]> {
        let Some(generic) = sig.generic_sig.clone() else {
            return current_type_arguments;
        };
        if current_type_arguments.len() == generic.formals.len() {
            return current_type_arguments;
        }
        let explicit = self.resolved_explicit_type_args(scope, call);
        let mut bindings = crate::symbol_resolver::seeded_gsig_binds(&generic, &explicit);
        let mut existing = crate::symbol_resolver::GSigBinds::default();
        for (declared, actual) in generic
            .params
            .iter()
            .copied()
            .zip(sig.params.iter().copied())
            .chain(std::iter::once((generic.ret, sig.ret)))
        {
            crate::symbol_resolver::unify_ty(declared, actual, &mut existing);
        }
        for (formal, actual) in existing {
            if !matches!(
                actual.non_null().kind(),
                crate::types::TyKind::TyParam(name, _) if name == formal
            ) {
                bindings.entry(formal).or_insert(actual);
            }
        }
        let inferred = crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            &generic,
            context_actual_types
                .iter()
                .copied()
                .enumerate()
                .map(|(parameter, actual)| (parameter, actual, true)),
            None,
        );
        for (formal, actual) in inferred {
            bindings.entry(formal).or_insert(actual);
        }
        apply_local_call_bindings(sig, &generic, &bindings)
    }
}

fn apply_local_call_bindings(
    sig: &mut Signature,
    generic: &crate::libraries::GenericSig,
    bindings: &crate::symbol_resolver::GSigBinds,
) -> Box<[Ty]> {
    sig.params = generic
        .params
        .iter()
        .map(|parameter| crate::symbol_resolver::ty_subst_keep_unbound(*parameter, bindings))
        .collect();
    sig.ret = crate::symbol_resolver::ty_subst_keep_unbound(generic.ret, bindings);
    bound_local_type_arguments(sig, bindings)
}

#[cfg(test)]
mod tests {
    use crate::ast::{Expr, ExprId};
    use crate::diag::DiagSink;
    use crate::types::Ty;

    #[test]
    fn lexical_member_generic_call_records_selected_type_arguments() {
        let source = "\
enum class Mode {
    FAST {
        fun <T> wrap(x: T): T = x
        override fun run(): String = wrap(\"ok\")
    };
    abstract fun run(): String
}
";
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(
                    expr,
                    Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), Expr::Name(name) if name == "wrap")
                )
                .then_some(ExprId(index as u32))
            })
            .expect("wrap call");
        assert_eq!(
            info.selected_generic_calls
                .get(&call)
                .map(|selected| selected.arguments()),
            Some([Some(Ty::String)].as_slice())
        );
    }

    #[test]
    fn local_context_parameter_call_binds_open_formal() {
        let source = "\
// LANGUAGE: +ContextParameters
class Slot<V>(val value: V)
fun Slot<String>.run(): String {
    context(s: Slot<T>)
    fun <T> pick(): Slot<T> = s
    return pick().value
}
";
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(
                    expr,
                    Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), Expr::Name(name) if name == "pick")
                )
                .then_some(ExprId(index as u32))
            })
            .expect("pick call");
        assert_eq!(
            match info.resolved_calls.get(&call) {
                Some(super::ResolvedCall::LocalFunction(local)) => {
                    Some(local.type_arguments.as_ref())
                }
                _ => None,
            },
            Some([Ty::String].as_slice())
        );
    }
}
