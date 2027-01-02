//! Lexical callable admission through the shared syntax-aware applicability contract.

use super::candidate_applicability::ApplicabilityLevel;
use super::*;

/// How well a lexical callable fits a call; the larger rank is the more specific fit.
pub(super) type LocalCallRank = (usize, std::cmp::Reverse<usize>, bool);

pub(super) struct ScoredLocalCall {
    pub(super) rank: LocalCallRank,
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
) -> Result<ScoredLocalCall, ApplicabilityLevel> {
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
    )
    .ok_or(ApplicabilityLevel::ArgumentsMappingError)?;
    let (selected, bindings) = if let Some(generic) = signature.generic_sig.as_ref() {
        let source = checker.fed_source();
        let whole_arrays = named_whole_array_varargs(&mapping, arg_names, &call_sig);
        let kinds = args
            .iter()
            .zip(arg_tys)
            .map(|(&argument, &actual)| checker.call_arg_kind_with_type(scope, argument, actual))
            .collect::<Vec<_>>();
        let inference_actuals = mapping
            .iter()
            .zip(args)
            .zip(&kinds)
            .zip(whole_arrays)
            .enumerate()
            .filter_map(
                |(argument, (((&parameter, &expression), kind), whole_array))| {
                    if !call_sig.parameter_contributes_to_inference(parameter)
                        || kind.is_expected_type_callable()
                    {
                        return None;
                    }
                    let parameter = parameter + context_count;
                    let declared = *generic.params.get(parameter)?;
                    Some((
                        argument,
                        parameter,
                        kind.inference_type(&source, declared),
                        whole_array || checker.file.is_spread_arg(expression),
                    ))
                },
            )
            .collect::<Vec<_>>();
        let adapted = checker.adapt_literal_inference_actuals(
            generic,
            signature.source_receiver,
            signature.vararg_index,
            None,
            &inference_actuals,
            &kinds,
        );
        let mut bindings =
            crate::symbol_resolver::infer_generic_call_bindings_with_receiver_from_symbols(
                &source,
                generic,
                signature.source_receiver,
                adapted.actuals.iter().copied(),
                signature.vararg_index,
            );
        // A call inside the function's own body passes its own type parameter on: general
        // inference ignores that identity pair, but the call still has its type argument.
        if let (Some(declared), Some(actual)) = (generic.receiver, signature.source_receiver) {
            crate::symbol_resolver::member_specialization::preserve_receiver_identity_bindings(
                declared,
                actual,
                &mut bindings,
            );
        }
        for ((&parameter, &actual), _) in mapping.iter().zip(arg_tys).zip(args) {
            if let Some(&declared) = generic.params.get(parameter + context_count) {
                crate::symbol_resolver::member_specialization::preserve_receiver_identity_bindings(
                    declared,
                    actual,
                    &mut bindings,
                );
            }
        }
        // Captured lexical formals already belong to the enclosing application. Only the
        // selected declaration's own formals may be inferred from this argument list.
        bindings.retain(|formal, _| generic.formals.contains(formal));
        if !crate::symbol_resolver::generic_bindings_satisfy_bounds(
            generic,
            &bindings,
            |actual, bound| checker.generic_bound_admits(actual, bound),
        ) || !crate::symbol_resolver::generic_witnesses_satisfy_bounds(
            generic,
            &bindings,
            generic
                .receiver
                .zip(signature.source_receiver)
                .map(|(declared, actual)| (declared, actual, None))
                .into_iter()
                .chain(mapping.iter().zip(arg_tys).zip(&kinds).filter_map(
                    |((&parameter, &actual), kind)| {
                        let declared = *generic.params.get(parameter + context_count)?;
                        Some((declared, actual, Some(kind)))
                    },
                )),
            |actual, bound| checker.generic_bound_admits(actual, bound),
        ) {
            return Err(ApplicabilityLevel::Inapplicable);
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
            return Err(ApplicabilityLevel::Inapplicable);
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
    )
    .ok_or(ApplicabilityLevel::Inapplicable)?;
    Ok(ScoredLocalCall {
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

/// The syntactic call a lexical callable is being specialized for.
pub(super) struct LexicalCallArguments<'a> {
    pub(super) args: &'a [ExprId],
    pub(super) candidate_tys: Option<&'a Vec<Ty>>,
    pub(super) callee: &'a str,
    pub(super) declaration: crate::ast::StmtId,
    pub(super) expected: Option<Ty>,
}

impl<'a> Checker<'a> {
    /// Specializes a generic lexical callable for one call and returns the selected type
    /// arguments, in formal order, when the callable is generic.
    pub(super) fn specialize_lexical_generic_callable(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        sig: &mut Signature,
        arguments: LexicalCallArguments<'_>,
    ) -> (
        Option<Vec<Option<Ty>>>,
        Option<Vec<super::context_argument_selection::ResolvedContextArgument>>,
    ) {
        let mut inferred_type_arguments = None;
        let context_sources;
        let mut selected_context_sources = None;
        let mut checked_actuals = Vec::new();
        // Lexical member callables (notably methods on an enum-entry subclass) own the
        // same generic specialization step as local functions. The origin changes only
        // receiver realization; it must not leave `T` unsubstituted before argument
        // checking merely because the callable dispatches through an entry receiver.
        if let Some(generic) = sig.generic_sig.clone() {
            let actuals = arguments.candidate_tys.cloned().unwrap_or_else(|| {
                arguments
                    .args
                    .iter()
                    .map(|&argument| {
                        if let Expr::Lambda { params, body } = self.file.expr(argument).clone() {
                            self.expr_inner_lambda(
                                scope,
                                argument,
                                None,
                                params,
                                body,
                                Some(arguments.callee),
                            )
                        } else {
                            self.expr(scope, argument)
                        }
                    })
                    .collect()
            });
            // The call is inferred like any other: the declaration enters the shared candidate
            // selection, which relates arguments, explicit type arguments and the expected result.
            let candidate = crate::module_symbols::source_member_function(
                arguments.callee,
                sig,
                None,
                crate::types::TypeName::ROOT,
                false,
            );
            let explicit = self.resolved_explicit_type_args(scope, call);
            let selection = self.select_callable_candidate(
                scope,
                super::CallArgs {
                    call,
                    args: arguments.args,
                    arg_tys: &actuals,
                },
                &explicit,
                None,
                super::CallResultConstraint::direct(arguments.expected),
                vec![candidate],
            );
            checked_actuals = actuals;
            let mut bindings = match selection {
                Some(
                    super::CallableCandidateSelection::Selected(mut selected)
                    | super::CallableCandidateSelection::MissingContext(mut selected),
                ) => {
                    // A formal proven to be several types keeps them all, as the parameter the
                    // argument check reads.
                    let sources = std::mem::take(&mut selected.context_sources);
                    selected_context_sources = (!sources.is_empty())
                        .then(|| sources.into_iter().collect())
                        .flatten();
                    let mut bindings = selected.bindings;
                    for (formal, others) in selected.intersection_bindings {
                        let Some(&primary) = bindings.get(formal.as_str()) else {
                            continue;
                        };
                        let parts = std::iter::once(primary).chain(others).collect::<Vec<_>>();
                        bindings.insert(
                            crate::types::TyParamName::new(&formal),
                            Ty::intersection(&parts),
                        );
                    }
                    bindings
                }
                // Inapplicable: the argument check reports against the explicit arguments.
                _ => crate::symbol_resolver::seeded_gsig_binds(&generic, &explicit),
            };
            let substitute = |ty: Ty, bindings: &crate::symbol_resolver::GSigBinds| {
                crate::symbol_resolver::ty_subst_keep_unbound(ty, bindings)
            };
            let wanted: Vec<Ty> = generic
                .params
                .iter()
                .take(self.local_function_context_count(arguments.declaration))
                .map(|&parameter| substitute(parameter, &bindings))
                .collect();
            // Selection already chose the context values within their bounds; asking again over
            // the solved types could only choose differently.
            context_sources = selected_context_sources.or_else(|| {
                self.context_arguments_for_lexical_call(
                    scope,
                    &wanted,
                    Some((&generic, &mut bindings)),
                    sig,
                )
            });
            sig.params = generic
                .params
                .iter()
                .map(|&parameter| substitute(parameter, &bindings))
                .collect();
            sig.ret = substitute(generic.ret, &bindings);
            inferred_type_arguments = Some(
                generic
                    .formals
                    .iter()
                    .map(|formal| bindings.get(formal.as_str()).copied())
                    .collect::<Vec<_>>(),
            );
        } else {
            let wanted = &sig.params[..self
                .local_function_context_count(arguments.declaration)
                .min(sig.params.len())];
            context_sources = self.context_arguments_for_lexical_call(scope, wanted, None, sig);
        }
        // A local function's call is committed like every other selected generic call, so a
        // formal the arguments leave open can still bind to a cast target or be reported.
        let argument_types = arguments
            .candidate_tys
            .map_or(checked_actuals.as_slice(), Vec::as_slice);
        sig.ret = self.commit_lexical_call(
            scope,
            call,
            sig,
            inferred_type_arguments.clone(),
            argument_types,
        );
        (inferred_type_arguments, context_sources)
    }

    /// A lexical callable is a selected generic call like any other module callable: its checked
    /// type arguments are committed once, here.
    pub(super) fn commit_lexical_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        sig: &Signature,
        inferred_arguments: Option<Vec<Option<Ty>>>,
        arg_tys: &[Ty],
    ) -> Ty {
        let call_sig = sig.call_sig();
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        self.commit_module_member_generic_call(
            call,
            intersection_inference::ModuleMemberGenericCall {
                signature: sig.generic_sig.as_ref(),
                inferred_arguments,
                explicit_type_args: &explicit_type_args,
                logical_arg_tys: arg_tys,
                call_sig: &call_sig,
            },
            sig.ret,
        )
    }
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

    #[test]
    fn local_call_binds_formal_from_an_enclosing_type_variable_argument() {
        let source = "\
fun <T> outer(outerValue: T): String {
    fun <S : T> forward(value: S): String = \"$value\"
    return forward(outerValue)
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
                        if matches!(file.expr(*callee), Expr::Name(name) if name == "forward")
                )
                .then_some(ExprId(index as u32))
            })
            .expect("forward call");
        let Some(super::ResolvedCall::LocalFunction(local)) = info.resolved_calls.get(&call) else {
            panic!("forward is not a resolved local function call");
        };
        // `S` is bound to the enclosing `T`, whose own bound is `Any?`; an unbound `S` would
        // stay a type variable bounded by `T`.
        let parameter = local.sig.params[0];
        assert!(
            matches!(
                parameter.kind(),
                crate::types::TyKind::TyParam(_, bound)
                    if bound == Ty::nullable(Ty::obj("kotlin/Any"))
            ),
            "{parameter:?}"
        );
    }
}
