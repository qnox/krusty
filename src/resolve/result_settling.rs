//! Whether a value's type is settled by what the value is given, or is still open for the position
//! it lands in.
//!
//! kotlinc completes a lambda's last value on its own when its type rests on something: a typed
//! argument or a receiver. A call whose result nothing but integer literals, lambdas and other open
//! calls give stays open, and is then completed together with the lambda it leaves. That matters
//! beside a valueless `return@label`: an open last value joins the exits' `Unit`, so the lambda's
//! type is `Any` rather than `Unit`, although the value itself is still discarded. The checker and
//! the signature solver both read this rule here.

use super::*;

/// How one value's type is settled, as an argument, a branch or a lambda's last value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Settling {
    Settled,
    IntegerLiteral,
    Lambda,
    Open,
}

/// The settling of a call's value. It is open when a formal its result mentions is given by neither
/// the receiver nor a settled argument, and no written type argument states it. `arguments` pairs
/// each value argument with the declared parameter it fills.
pub(crate) fn call_settling(
    signature: &GenericSig,
    writes_type_arguments: bool,
    arguments: &[(usize, Settling)],
) -> Settling {
    if writes_type_arguments {
        return Settling::Settled;
    }
    let open = (0..signature.formals.len()).any(|index| {
        let mentions = |ty: Ty| ty_mentions_param(ty, &signature.formals[index..=index]);
        mentions(signature.ret)
            && !signature.receiver.is_some_and(mentions)
            && !arguments.iter().any(|&(parameter, settling)| {
                settling == Settling::Settled
                    && signature
                        .params
                        .get(parameter)
                        .is_some_and(|&ty| mentions(ty))
            })
    });
    if open {
        Settling::Open
    } else {
        Settling::Settled
    }
}

/// The settling of a conditional's value from its branches, leaving out those that never produce
/// one. One open branch leaves it open, and so do branches that are all integer literals.
pub(crate) fn branches_settling(branches: &[Settling]) -> Settling {
    let integer_literals = !branches.is_empty()
        && branches
            .iter()
            .all(|&branch| branch == Settling::IntegerLiteral);
    if integer_literals || branches.contains(&Settling::Open) {
        Settling::Open
    } else {
        Settling::Settled
    }
}

/// The type of a lambda whose exits give `Unit` and whose open last value has `value`: `Any`,
/// nullable when the value is. `None` when the result stays `Unit`.
pub(crate) fn open_value_joined_with_unit(value: Ty) -> Option<Ty> {
    match value {
        Ty::Unit | Ty::Nothing | Ty::Error => None,
        value if value.non_null() == Ty::Nothing => None,
        value if value.admits_null() => Some(Ty::nullable(Ty::obj("kotlin/Any"))),
        _ => Some(Ty::obj("kotlin/Any")),
    }
}

impl Checker<'_> {
    /// [`Settling`] of the checked value `expression`, from the selections recorded for it.
    pub(super) fn value_settling(&self, expression: ExprId) -> Settling {
        let branches = |values: &[ExprId]| {
            let settled: Vec<Settling> = values
                .iter()
                .filter(|&&value| self.expr_types[value.0 as usize] != Ty::Nothing)
                .map(|&value| self.value_settling(value))
                .collect();
            branches_settling(&settled)
        };
        match self.file.expr(expression) {
            Expr::IntLit(_) => Settling::IntegerLiteral,
            Expr::Unary { operand, .. } if matches!(self.file.expr(*operand), Expr::IntLit(_)) => {
                Settling::IntegerLiteral
            }
            Expr::Lambda { .. } if !self.file.anon_fun_lambdas.contains(&expression.0) => {
                Settling::Lambda
            }
            Expr::Block {
                trailing: Some(value),
                ..
            } => self.value_settling(*value),
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => branches(&[*then_branch, *else_branch]),
            Expr::When { arms, .. } => {
                branches(&arms.iter().map(|arm| arm.body).collect::<Vec<_>>())
            }
            Expr::Try { body, catches, .. } => branches(
                &std::iter::once(*body)
                    .chain(catches.iter().map(|catch| catch.body))
                    .collect::<Vec<_>>(),
            ),
            Expr::Elvis { lhs, rhs } => branches(&[*lhs, *rhs]),
            Expr::NotNull { operand } => branches(&[*operand]),
            Expr::Call { .. } => self.call_value_settling(expression),
            _ => Settling::Settled,
        }
    }

    fn call_value_settling(&self, call: ExprId) -> Settling {
        let Some(signature) = self.selected_result_signature(call) else {
            return Settling::Settled;
        };
        let arguments: Vec<(usize, Settling)> = self
            .resolved_call_arg_slots
            .get(&call)
            .into_iter()
            .flat_map(|commitment| &commitment.argument_bindings)
            .map(|binding| (binding.parameter, self.value_settling(binding.argument)))
            .collect();
        let writes_type_arguments = self
            .file
            .call_type_args
            .get(&call.0)
            .is_some_and(|written| !written.is_empty());
        call_settling(&signature, writes_type_arguments, &arguments)
    }
}
