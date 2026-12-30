//! A postponed call's lambda whose result still leaves a producer's variable open.
//!
//! The refinement loop feeds a changed solution back only into a lambda's inputs: a lambda's own
//! result changing is not new contextual input for its body. A lambda returning several values
//! (`if (c) return@map listOf(it)` then `listOf()`) solves its result from the producers that
//! constrain it, and a sibling producer nothing constrains (`listOf()`) never sees that result.
//! kotlinc relates every returned value to the lambda's result variable, so the producer's variable
//! takes the solution. The solved result is passed to the lambda once, after the fixed point.

use super::postponed_constraints::{PostponedCallConstraints, PostponedRefinementSite};
use super::*;

impl<'a> PostponedRefinementSite<'a, '_> {
    /// The declared function parameter the argument at `index` is passed to: its type, whether it
    /// has a receiver, whether it is inlined, and the call's formals.
    pub(super) fn function_parameter(
        &self,
        index: usize,
    ) -> Option<(Ty, bool, bool, &'a [crate::types::TyParamName])> {
        let selected = self.selected_shape.and_then(|shape| {
            let declared = *shape.argument_parameters.get(index)?;
            let has_receiver = shape
                .receivers
                .as_ref()
                .and_then(|receivers| receivers.get(index))
                .copied()
                .flatten()
                .is_some();
            let inline = shape.inlines_argument(index).unwrap_or(false);
            Some((
                declared,
                has_receiver,
                inline,
                shape.generic_formals.as_slice(),
            ))
        });
        selected.or_else(|| {
            let signature = self.known_signature?;
            let generic = signature.generic_sig.as_ref()?;
            let parameter = self
                .parameter_by_argument
                .and_then(|parameters| parameters.get(index))
                .copied()
                .unwrap_or(index);
            Some((
                *generic.params.get(parameter)?,
                signature
                    .lambda_recv
                    .get(parameter)
                    .copied()
                    .unwrap_or(false),
                signature.inlines_lambda_for(parameter),
                generic.formals.as_slice(),
            ))
        })
    }
}

impl Checker<'_> {
    /// Check a lambda that has no function type from its context once more against the result
    /// its returned values solved, when one of those values is an unconstrained producer
    /// (`if (c) return@x empty(); empty<String>()`). Nothing else tells the producer its
    /// variable: kotlinc relates every returned value to the one result variable.
    pub(super) fn recheck_standalone_lambda_with_open_results(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        checked: Ty,
        label: Option<&str>,
    ) -> Ty {
        if !self.lambda_shares_constraint_system(lambda) {
            return checked;
        }
        let Expr::Lambda { body, .. } = self.file.expr(lambda) else {
            return checked;
        };
        let TyKind::Fun(signature) = checked.kind() else {
            return checked;
        };
        if signature.ret == Ty::Error || signature.ret.mentions_pending() {
            return checked;
        }
        let mut values = Vec::new();
        self.lambda_return_values(lambda, *body, &mut values);
        if values.len() < 2
            || !values
                .iter()
                .any(|&value| self.unbound_call_result_signature(value).is_some())
            || self.lambda_result_completes_unconstrained_producer(&[lambda], signature.ret)
        {
            return checked;
        }
        self.check_lambda_with_function_type_labeled(scope, lambda, signature, false, label)
    }

    /// Check once more, against its solved function type, each lambda argument whose value is an
    /// unconstrained producer, so that producer's variable takes the lambda's solved result.
    pub(super) fn recheck_lambdas_with_open_results(
        &mut self,
        site: &PostponedRefinementSite<'_, '_>,
        argument_types: &mut [Ty],
        known_bindings: &crate::symbol_resolver::GSigBinds,
        constraints: &PostponedCallConstraints,
    ) {
        for (index, &argument) in site.arguments.iter().enumerate() {
            let Expr::Lambda { body, .. } = self.file.expr(argument) else {
                continue;
            };
            let Some((declared, has_receiver, inline, _)) = site.function_parameter(index) else {
                continue;
            };
            let mut values = Vec::new();
            self.lambda_return_values(argument, *body, &mut values);
            // One value is the lambda's whole result: its own expectation already fixed it.
            if values.len() < 2
                || !values
                    .iter()
                    .any(|&value| self.unbound_call_result_signature(value).is_some())
            {
                continue;
            }
            let expected = crate::types::ty_subst_keep_unbound_closed(declared, known_bindings);
            // The result must be solved by something other than that producer's own completion
            // (`run { m() }` records `Nothing`), which would fix the variable to `Nothing`.
            let solved = matches!(expected.non_null().kind(), TyKind::Fun(function)
            if !constraints.mentions_formal(function.ret)
                && !self.lambda_result_completes_unconstrained_producer(
                    &[argument],
                    function.ret,
                ));
            if !solved {
                continue;
            }
            argument_types[index] = self.with_argument_lambda(argument, inline, |checker| {
                checker.check_argument_expected(
                    site.scope,
                    argument,
                    expected,
                    has_receiver,
                    site.call_label,
                )
            });
        }
    }
}
