//! [`Settling`] of a compact signature expression, and the result of a lambda that valueless
//! exits leave with a last value: see [`crate::resolve::result_settling`].

use super::{SigExpr, SigExprId, SignatureGraph, SignatureSemantics};
use crate::fir::{OriginId, ResolvedTy};
use crate::fx_hash::HashMap;
use crate::resolve::result_settling::{branches_settling, open_value_joined_with_unit, Settling};
use crate::types::Ty;

type Evaluated = HashMap<SigExprId, ResolvedTy>;

/// The lambda's result: `Unit`, or the join of its exits' `Unit` with a last value of type `value`
/// that is still open.
pub(super) fn exit_unit_result<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    evaluated: &Evaluated,
    last: SigExprId,
    value: ResolvedTy,
) -> ResolvedTy {
    let joined = (settling(semantics, graph, evaluated, last) == Settling::Open)
        .then(|| open_value_joined_with_unit(value.get()))
        .flatten();
    ResolvedTy::new(joined.unwrap_or(Ty::Unit)).expect("`Unit` and `Any` are publishable")
}

fn settling<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    evaluated: &Evaluated,
    expression: SigExprId,
) -> Settling {
    let of = |expression| settling(semantics, graph, evaluated, expression);
    let branches = |values: &[SigExprId]| {
        let settled: Vec<Settling> = values
            .iter()
            .filter(|value| {
                evaluated
                    .get(value)
                    .is_none_or(|ty| ty.get() != Ty::Nothing)
            })
            .map(|&value| of(value))
            .collect();
        branches_settling(&settled)
    };
    let call = |origin: OriginId, arguments| {
        let settled: Vec<Settling> = graph
            .call_arguments(arguments)
            .iter()
            .map(|argument| of(argument.value))
            .collect();
        if semantics.call_is_open(origin, &settled) {
            Settling::Open
        } else {
            Settling::Settled
        }
    };
    match graph.expr(expression) {
        Some(SigExpr::IntegerLiteral(_)) => Settling::IntegerLiteral,
        Some(SigExpr::Function { .. } | SigExpr::ContextualFunction { .. }) => Settling::Lambda,
        Some(SigExpr::BindingRead(_) | SigExpr::MutableLocalFlow { .. }) => Settling::Settled,
        Some(SigExpr::Call {
            target, arguments, ..
        }) => graph
            .callable_selection(target)
            .map_or(Settling::Settled, |selection| {
                call(selection.origin, arguments)
            }),
        Some(SigExpr::MemberCall {
            origin, arguments, ..
        }) => call(origin, arguments),
        Some(SigExpr::Join { operands, .. }) => branches(graph.operands(operands)),
        Some(SigExpr::NotNullOperator(value)) => branches(&[value]),
        Some(SigExpr::Nullable(value) | SigExpr::NonNullable(value)) => of(value),
        Some(
            SigExpr::Sequence { result, .. }
            | SigExpr::ScopedReceiver { result, .. }
            | SigExpr::ExpectedValue { value: result, .. }
            | SigExpr::StableNarrowed { value: result, .. },
        ) => of(result),
        _ => Settling::Settled,
    }
}
