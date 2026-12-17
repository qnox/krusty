//! The source-member rung of lambda shaping for an unqualified call.
//!
//! The implicit receivers are swept innermost first for a source member that can shape the call's
//! lambdas. The depth of the receiver that answered bounds the per-receiver sweep of classpath
//! members and extensions: only receivers strictly inside it may override this answer.

use crate::ast::ExprId;
use crate::types::Ty;

use super::lambda_expectation::{
    module_member_lambda_shape, MemberLambdaShape, WrittenCallArguments,
};
use super::{Checker, CheckerScope, PartialArguments};

impl Checker<'_> {
    /// The innermost implicit receiver whose source member shapes the lambdas of `name(args)`,
    /// with its depth in the receiver tower.
    pub(super) fn implicit_source_member_lambda_shape(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        name: &str,
        args: &[ExprId],
        partial: &[Option<Ty>],
        expected: Option<Ty>,
    ) -> Option<(usize, MemberLambdaShape)> {
        let arg_names = self.file.call_arg_names.get(&call.0).cloned();
        self.implicit_member_receiver_types(scope)
            .into_iter()
            .enumerate()
            .find_map(|(depth, receiver)| {
                let (member, generic_member) = self.module_member_lambda_plan(
                    scope,
                    call,
                    receiver,
                    name,
                    PartialArguments {
                        args,
                        types: partial,
                    },
                    expected,
                );
                let member = member?;
                let contextual = self.contextual_call_shape(
                    scope,
                    &member.params,
                    &member.call_sig,
                    member.context_count,
                    arg_names.as_deref(),
                )?;
                module_member_lambda_shape(
                    &self.fed_source(),
                    &member,
                    generic_member.as_ref(),
                    &contextual,
                    WrittenCallArguments {
                        args,
                        names: arg_names.as_deref(),
                        trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
                        file: self.file,
                    },
                )
                .map(|shape| (depth, shape))
            })
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{Expr, ExprId};
    use crate::diag::DiagSink;
    use crate::types::Ty;

    #[test]
    fn implicit_source_member_postponed_call_completes_outer_and_inner_formals() {
        let source = "\
class Boxed<E> {
    fun resolve(value: E) {}
}
class Host {
    fun <T> first(block: Boxed<T>.() -> Unit): Boxed<T> = Boxed()
    fun <U> second(value: Boxed<U>): U? = null
    fun test() {
        second(first { resolve(\"\") })
    }
}
";
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        for target_name in ["first", "second"] {
            let call = file
                .expr_arena
                .iter()
                .enumerate()
                .find_map(|(index, expr)| {
                    matches!(
                        expr,
                        Expr::Call { callee, .. }
                            if matches!(file.expr(*callee), Expr::Name(name) if name == target_name)
                    )
                    .then_some(ExprId(index as u32))
                })
                .unwrap_or_else(|| panic!("missing call to {target_name}"));
            assert_eq!(
                info.selected_generic_calls
                    .get(&call)
                    .map(|selected| selected.arguments()),
                Some([Some(Ty::String)].as_slice()),
                "wrong bindings for {target_name}"
            );
        }
    }
}
