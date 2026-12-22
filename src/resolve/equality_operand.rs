//! Typing the right-hand operand of an equality: one rule shared by `a == b` and the candidate of
//! a `when (subject)` condition, which kotlinc compares with `==` as well.

use super::{Checker, CheckerScope};
use crate::ast::{Expr, ExprId};
use crate::types::{Ty, TyKind};

fn contains_bottom_evidence(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Nothing | TyKind::Null => true,
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => contains_bottom_evidence(inner),
        TyKind::Obj(_, arguments) => arguments.iter().copied().any(contains_bottom_evidence),
        TyKind::Fun(function) => {
            function
                .params
                .iter()
                .copied()
                .any(contains_bottom_evidence)
                || contains_bottom_evidence(function.ret)
        }
        _ => false,
    }
}

impl Checker<'_> {
    /// The type of `operand`, compared with `==` against a value of type `known`. The known type is
    /// an expectation only where the operand's own result is bound by it: a bare name under the
    /// context-sensitive-resolution feature, or a generic construction (`known == Box(null)` solves
    /// `Box<T : Any>`). Any other operand is typed on its own, so a generic call such as
    /// `run { "yes" }` keeps the non-null type its lambda returns.
    pub(super) fn equality_operand_type(
        &mut self,
        scope: &CheckerScope<'_>,
        known: Ty,
        operand: ExprId,
    ) -> Ty {
        if known == Ty::Error || known.mentions_pending() {
            return self.expr(scope, operand);
        }
        if self
            .file
            .language
            .context_sensitive_resolution_using_expected_type
            && matches!(self.file.expr(operand), Expr::Name(_))
        {
            return self.expr_expected(scope, operand, known);
        }
        let provisional = self.expr(scope, operand);
        // Generic construction is bidirectional in equality without the context-sensitive name
        // feature: probe the generic signature, then commit the known type as the result
        // expectation. Bare enum entries and nested classifier names stay gated by that feature.
        if self.call_result_can_bind_expected(operand, known)
            && (self.unbound_contextual_result_signature(operand).is_some()
                || contains_bottom_evidence(provisional))
        {
            self.expr_expected(scope, operand, known)
        } else {
            provisional
        }
    }
}
