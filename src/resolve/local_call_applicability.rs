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
}
