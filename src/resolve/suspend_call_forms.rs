//! kotlinc's checks on how `suspend` is written as a call. Bare `suspend { … }` is the built-in
//! `kotlin.suspend` with a trailing lambda (the language reads it as a modifier once
//! `ParseLambdaWithSuspendModifier` is on); every other form of that function is rejected, and a
//! different callable named `suspend` is warned that the bare form is about to mean the modifier.

use crate::ast::Expr;
use crate::libraries::LibraryCallable;
use crate::types::{type_name, SemanticCallableOwner};

use super::{Checker, ExprId, ExprLowering, ResolvedCall};

/// Whether `callable` is the standard library's `kotlin.suspend`.
pub(super) fn is_built_in_suspend(callable: &LibraryCallable) -> bool {
    callable.name == "suspend"
        && callable.declaration_owner == Some(SemanticCallableOwner::Package(type_name("kotlin")))
}

impl Checker<'_> {
    /// Check a finalized call or callable reference named `suspend` against the forms kotlinc allows.
    pub(super) fn check_suspend_call_form(&mut self, expression: ExprId) {
        match self.file.expr(expression) {
            Expr::Call { callee, .. } => {
                let callee = *callee;
                let plain = matches!(self.file.expr(callee), Expr::Name(name) if name == "suspend");
                let member = matches!(self.file.expr(callee), Expr::Member { name, .. } if name == "suspend");
                self.check_suspend_call(expression, plain, plain || member);
            }
            Expr::SafeCall { name, .. } => {
                self.check_suspend_call(expression, false, name == "suspend")
            }
            Expr::CallableRef {
                receiver: None,
                name,
            } if name == "suspend" => self.check_suspend_reference(expression),
            _ => {}
        }
    }

    /// `plain_callee`: the call is written `suspend …` with no qualifier; `named_suspend`: whatever
    /// the qualifier, the callee name is `suspend`.
    fn check_suspend_call(&mut self, call: ExprId, plain_callee: bool, named_suspend: bool) {
        if !named_suspend {
            return;
        }
        let selected = self.resolved_calls.get(&call);
        let invoked_value = matches!(
            self.expr_lowers.get(&call),
            Some(ExprLowering::Invoke { .. })
        );
        if selected.is_none() && !invoked_value {
            return;
        }
        let built_in = matches!(selected, Some(ResolvedCall::TopLevel(top_level))
            if is_built_in_suspend(&top_level.callable));
        // `suspend { … }` with neither parentheses nor type arguments.
        let bare = self.file.lambda_only_calls.contains(&call.0)
            && !self.file.call_type_args.contains_key(&call.0);
        let span = self.call_callee_name_span(call);
        if built_in {
            if !(bare && plain_callee) {
                self.diags.report_error(
                    span,
                    crate::diagnostic_wording::non_modifier_form_for_built_in_suspend(),
                );
            }
        } else if bare {
            self.diags.report_error(
                span,
                crate::diagnostic_wording::modifier_form_for_non_built_in_suspend(),
            );
        }
    }

    fn check_suspend_reference(&mut self, reference: ExprId) {
        let target = match self.expr_lowers.get(&reference) {
            Some(ExprLowering::TopLevelFunctionRef(selected)) => &selected.target,
            Some(ExprLowering::AdaptedRef { target, .. }) => target.as_ref(),
            _ => return,
        };
        if is_built_in_suspend(target) {
            let span = self.member_name_span(reference, "suspend");
            self.diags.report_error(
                span,
                crate::diagnostic_wording::non_modifier_form_for_built_in_suspend(),
            );
        }
    }
}
