//! The `contains` call an `in` or `!in` wrote, which kotlinc marks with its `IN` statement origin.

use super::*;
use crate::fir::FirExprKind;

impl BodyFirChecker<'_> {
    /// The checked `contains` call an `in` or `!in` wrote, as the containment kotlinc marks with its
    /// `IN` statement origin. An explicit call of the same declaration stays a plain call. The `!in`
    /// negation is its own source node.
    pub(super) fn operator_containment(
        &self,
        expression: ExprId,
        kind: FirExprKind,
    ) -> FirExprKind {
        match kind {
            FirExprKind::Call(call)
                if self.file.operator_token_spans.contains_key(&expression.0) =>
            {
                FirExprKind::ContainmentCall {
                    call,
                    negated: false,
                }
            }
            kind => kind,
        }
    }
}
