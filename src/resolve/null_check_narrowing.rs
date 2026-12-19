//! Narrowings proven by a null check on an expression.

use crate::ast::{Expr, ExprId};
use crate::diag::Span;
use crate::types::Ty;

use super::scope::NarrowPath;
use super::{Checker, CheckerScope, DeclinedFlowNarrowing};

impl Checker<'_> {
    /// Narrowings from a `!= null`/`== null` proof on `operand`: the operand's whole ACCESS PATH
    /// (`a.b != null` proves `a.b` non-null) — and, for a SAFE-CALL chain (`a?.b?.c != null`),
    /// every prefix too, since a non-null safe-call result means every link held (kotlinc narrows
    /// the root receiver in the branch). Only stable paths narrow soundly. A call's non-null
    /// result proves its contract's `returnsNotNull()` effect, and a stable value's proves what
    /// the value's initializer implies. Every non-null proof (`!= null`, `!!`, `?: return`, a
    /// contract's `value != null`) goes through here or [`Checker::null_proof_or_decline`].
    pub(super) fn null_check_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        let _ =
            self.collect_non_null_narrowings_at(scope, operand, out, declined, self.span(operand));
    }

    /// Variant of [`Self::null_check_narrowings`] whose stability check uses an explicit proof
    /// site (for example, the end of a `when` arm's conditions when evaluating a subject read).
    pub(super) fn null_check_narrowings_at(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) {
        let _ = self.collect_non_null_narrowings_at(scope, operand, out, declined, site);
    }

    /// Collect the proof and return the already selected root of a chain ending in a call.
    pub(super) fn collect_non_null_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) -> Option<NarrowPath> {
        self.collect_non_null_narrowings_at(scope, operand, out, declined, self.span(operand))
    }

    fn collect_non_null_narrowings_at(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) -> Option<NarrowPath> {
        let Some(path) = self.expr_access_path(operand) else {
            // A call's non-null result proves its contract's `returnsNotNull() implies …`.
            self.contract_result_narrowings(
                scope,
                operand,
                crate::contracts::ReturnsValue::NotNull,
                out,
                declined,
            );
            // Not a property path. A SAFE-CALL chain ending in a method (`u?.f() != null`,
            // `u?.f() ?: return`) is no property read, but a non-null result still proves the
            // chain's ROOT receiver non-null — it only completes when every `?.` held.
            let mut root = operand;
            while let Expr::SafeCall { receiver, .. } = self.file.expr(root) {
                root = *receiver;
            }
            // A non-null safe cast (`x as? T`, or a safe-call chain rooted at one) proves `x is T`.
            // `null as? T` is null even when `T`'s bound admits null, so the result still proves
            // the operand and the safe-call receiver it holds. An ordinary `is T` does not.
            if let Some(test) = self.safe_cast_type_test(root) {
                let operand = test.operand;
                let test_site = test.site;
                self.type_test_narrowings(scope, test, out, declined);
                if let Some(path) = self.expr_access_path(operand) {
                    self.implied_non_null_narrowings(scope, &path, out, declined, test_site);
                }
                if matches!(self.file.expr(operand), Expr::SafeCall { .. }) {
                    self.null_check_narrowings_at(scope, operand, out, declined, site);
                }
                return None;
            }
            let root_path = self.expr_access_path(root)?;
            self.null_proof_or_decline(scope, &root_path, out, declined, site);
            return (root != operand).then_some(root_path);
        };
        // A plain chain's proof covers only the full path; a safe-call chain's covers every prefix.
        let shortest = if matches!(self.file.expr(operand), Expr::SafeCall { .. }) {
            0
        } else {
            path.segments.len()
        };
        for len in (shortest..=path.segments.len()).rev() {
            let prefix = NarrowPath {
                root: path.root.clone(),
                segments: path.segments[..len].to_vec(),
            };
            self.null_proof_or_decline(scope, &prefix, out, declined, site);
        }
        None
    }
}
