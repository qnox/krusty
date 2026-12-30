//! The bound reference `value::invoke` on a function-typed value.

use super::*;

impl Checker<'_> {
    /// Select the `invoke` of the function type `receiver` carries and record the reference, or
    /// `None` when `receiver` is no function type or `expected` does not admit it.
    pub(super) fn function_invoke_reference(
        &mut self,
        expression: ExprId,
        receiver: Ty,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let TyKind::Fun(function) = receiver.non_null().kind() else {
            return None;
        };
        let selected = match expected.map(|ty| ty.kind()) {
            Some(TyKind::Fun(expected))
                if self.callable_ref_is_compatible(
                    &function.params,
                    function.ret,
                    function.suspend,
                    expected,
                    true,
                ) =>
            {
                // An expectation that still names the enclosing call's open type variables fixes
                // nothing: the reference keeps its own shape and the call solves its variables
                // from it.
                if Ty::from(TyKind::Fun(expected)).mentions_ty_param() {
                    Ty::from(TyKind::Fun(function))
                } else {
                    Ty::from(TyKind::Fun(expected))
                }
            }
            Some(TyKind::Fun(_)) => return None,
            Some(_) | None => Ty::from(TyKind::Fun(function)),
        };
        self.expr_lowers.insert(
            expression,
            ExprLowering::FunctionInvokeReference {
                target: Ty::from(TyKind::Fun(function)),
                signature: selected,
            },
        );
        self.callable_reference_types.insert(expression, selected);
        Some(selected)
    }
}
