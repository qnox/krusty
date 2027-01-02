//! Whether an expression stands directly as a call value argument. kotlinc postpones such an
//! operand into its call, so a failure reports the call's candidates; the same operand elsewhere is
//! checked against its expected type only after it resolves.

use super::*;

/// The call argument [`Checker::check_argument_expected`] is committing to its parameter, and the
/// one committed to a formal that names a type variable of its call.
#[derive(Default)]
pub(super) struct CheckedCallArgument {
    pub(super) committing: Option<ExprId>,
    /// The call's other arguments bind such a formal, so the selection's substitution of it is not
    /// a parameter fixed before the call.
    pub(super) open_formal: Option<ExprId>,
}

impl Checker<'_> {
    /// Check the call value argument `expression` against its parameter type `expected`.
    pub(super) fn check_argument_expected(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expected: Ty,
        has_receiver: bool,
        label: Option<&str>,
    ) -> Ty {
        let outer = self.checked_call_argument.committing.replace(expression);
        let ty = self.check_expected_operand(scope, expression, expected, has_receiver, label);
        self.checked_call_argument.committing = outer;
        ty
    }

    /// Check `expression` against `expected`, giving a lambda its contextual function shape.
    pub(super) fn check_expected_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expected: Ty,
        has_receiver: bool,
        label: Option<&str>,
    ) -> Ty {
        let expected = self.declared_function_semantic_type(expected);
        if matches!(self.file.expr(expression), Expr::Lambda { .. })
            && !self.file.anon_fun_receivers.contains_key(&expression.0)
        {
            if let TyKind::Fun(signature) = expected.non_null().kind() {
                let checked = if Self::type_is_lexically_fixed(scope, signature.ret) {
                    self.check_lambda_with_fixed_function_type_and_params_labeled(
                        scope,
                        expression,
                        signature,
                        &signature.params,
                        has_receiver,
                        label,
                    )
                } else {
                    self.check_lambda_with_function_type_labeled(
                        scope,
                        expression,
                        signature,
                        has_receiver,
                        label,
                    )
                };
                crate::trace_compiler!(
                    "lambda_apply",
                    "contextual lambda expression={expression:?} expected={expected:?} checked={checked:?}"
                );
                return checked;
            }
        }
        self.expr_expected(scope, expression, expected)
    }

    /// Check the call or safe call `call`, its value arguments included.
    pub(super) fn checking_call<T>(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        check: impl FnOnce(&mut Self) -> T,
    ) -> T {
        // A previous walk of this call must not suppress report-mode diagnostics, and the family
        // yielded during this walk does not outlive it: a later level that already selected has
        // cleared its own entry, and every other exit drops it here.
        self.clear_retained_member_extension_rejection(call);
        // A safe call's result names the enclosing declaration's type parameters as fixed types
        // too, so the lexical formals are recorded for every kind of call.
        self.record_call_site_lexical_formals(scope, call);
        self.checked_calls.push(call);
        let checked = check(self);
        self.checked_calls.pop();
        self.clear_retained_member_extension_rejection(call);
        self.finalize_postponed_context_sensitive_call_arguments(scope, call);
        checked
    }

    /// Whether `expression` is a value argument of a call being checked, or the argument being
    /// committed to its parameter (a constructor delegation's or an enum entry's).
    pub(super) fn is_call_value_argument(&self, expression: ExprId) -> bool {
        self.checked_call_argument.committing == Some(expression)
            || self
                .checked_calls
                .iter()
                .any(|&call| match self.file.expr(call) {
                    Expr::Call { args, .. }
                    | Expr::SafeCall {
                        args: Some(args), ..
                    } => args.contains(&expression),
                    _ => false,
                })
    }
}
