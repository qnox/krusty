//! Which lambdas a selected inline call splices, and the checks that hold only for those.

use super::*;

impl Checker<'_> {
    /// Commit inline-lambda capture semantics from one already-selected callable. Candidate probing may
    /// contextually type a lambda, but only selection may decide whether that lambda is spliced or
    /// boxes its captures (`crossinline`/`noinline`). The checker-owned slot map supplies the exact parameter
    /// for named/default/trailing-lambda calls, so lowering never reconstructs this decision from syntax.
    pub(super) fn mark_selected_inline_lambdas(
        &mut self,
        call: ExprId,
        inline: crate::libraries::InlineKind,
        call_sig: &CallSig,
        declared_params: &[Ty],
    ) {
        let Some(slots) = self.resolved_call_arg_slots.get(&call).cloned() else {
            return;
        };
        for (parameter, argument) in slots.into_iter().enumerate() {
            let Some(argument) = argument else { continue };
            if !matches!(self.file.expr(argument), Expr::Lambda { .. }) {
                continue;
            }
            let expansion = crate::types::InlineExpansionMode::declared(
                false,
                declared_params.get(parameter).is_some_and(|ty| ty.is_fun()),
                call_sig
                    .inline_modifiers
                    .get(parameter)
                    .copied()
                    .unwrap_or_default(),
            );
            if inline.can_inline() && expansion == crate::types::InlineExpansionMode::Splice {
                self.check_inlined_lambda_annotations(argument);
            }
            let target = if inline.can_inline()
                && call_sig
                    .inline_modifiers
                    .get(parameter)
                    .is_some_and(|modifier| modifier.runs_in_caller_frame())
            {
                LambdaCapture::InlineSplice
            } else {
                LambdaCapture::Closure
            };
            self.update_lambda_info(argument, |info| info.capture = target);
        }
    }
}
