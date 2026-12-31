//! A callable reference's result position, open over what a call's other arguments bound.
//!
//! In `list.fold(Empty, Context::plus)` the initial value gives `R` the lower bound `Empty`. That
//! is what the reference's receiver has to accept, but the result `R` is a supertype of it that the
//! referenced `plus` still supplies. Holding the result to `Empty` rejects every overload.

use super::*;

impl Checker<'_> {
    /// Whether a callable reference fits once it contributes to a result that the call's other
    /// arguments bind only from below. The inputs stay as `expected` has them and the result is
    /// left as `declared` names the callee's variable.
    pub(super) fn reference_fits_with_open_result(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        (declared, lower_bounded): (Option<Ty>, &[crate::types::TyParamName]),
        expected: Option<Ty>,
    ) -> bool {
        let Expr::CallableRef { receiver, name } = self.file.expr(argument) else {
            return false;
        };
        let (Some(declared), Some(expected)) = (declared, expected) else {
            return false;
        };
        let (TyKind::Fun(declared), TyKind::Fun(expected)) =
            (declared.non_null().kind(), expected.non_null().kind())
        else {
            return false;
        };
        if !ty_mentions_param(declared.ret, lower_bounded) {
            return false;
        }
        let open = Ty::fun_with_shape(
            expected.params.clone(),
            declared.ret,
            expected.context_count,
            expected.has_receiver,
            expected.suspend,
        );
        let Some(receiver) = receiver else {
            return self.callable_reference_adapts_to(scope, argument, open);
        };
        let TyKind::Fun(open) = open.kind() else {
            unreachable!("a function type with an open result")
        };
        self.receiver_qualified_callable_reference_adapts_to(scope, *receiver, name, open)
            == Some(true)
    }
}

/// The callee variables that only arguments bound, and only from below: some typed argument's
/// parameter is the bare variable, none mentions it any other way, the receiver does not mention
/// it, and no explicit type argument names it. `arguments` pairs each argument's declared parameter
/// with whether the argument is already typed.
pub(super) fn lower_bounded_formals(
    signature: &crate::libraries::GenericSig,
    type_arguments: &[Ty],
    arguments: &[(Ty, bool)],
) -> Vec<crate::types::TyParamName> {
    signature
        .formals
        .iter()
        .enumerate()
        .filter(|(index, formal)| {
            let formal = std::slice::from_ref(*formal);
            let explicit = type_arguments
                .get(*index)
                .is_some_and(|ty| *ty != Ty::Error);
            let receiver = signature
                .receiver
                .is_some_and(|receiver| ty_mentions_param(receiver, formal));
            let mut mentions = arguments
                .iter()
                .filter(|(declared, typed)| *typed && ty_mentions_param(*declared, formal))
                .peekable();
            !explicit
                && !receiver
                && mentions.peek().is_some()
                && mentions.all(|(declared, _)| {
                    declared.non_null().ty_param_name() == Some(formal[0].as_str())
                })
        })
        .map(|(_, formal)| *formal)
        .collect()
}
