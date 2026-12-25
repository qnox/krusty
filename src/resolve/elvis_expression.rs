//! Elvis-expression typing, sibling completion, and checked result-value publication.

use super::receiver_flow::CompletedFlow;
use super::*;
use crate::types::TyKind;

impl Checker<'_> {
    pub(super) fn expr_inner_elvis(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        expected: Option<Ty>,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Ty {
        let t = {
            let conditional_expected = conditional_branch::usable_expected(scope, expected);
            let lt0 = match conditional_expected {
                // The left branch is observed only after an implicit null test. Its NON-null value
                // must fit the enclosing expectation, but the expression itself may return null;
                // therefore `String` contextually types the left as `String?`. Passing the exact
                // non-null expectation into a generic call prematurely constrained its result and
                // rejected valid shapes such as `nullable.let(::nullableResult) ?: fallback`.
                Some(ty) => self.expr_expected(scope, lhs, Ty::nullable(ty)),
                None => self.expr(scope, lhs),
            };
            // The non-null LHS constrains an otherwise underdetermined generic fallback:
            // `map[key] ?: emptyList()` must infer the element type from `map[key]`, just as the
            // same generic call is retyped from an enclosing callable parameter elsewhere.
            let mut lt = lt0.not_null_operator_result(self.file.language.reference);
            // The right operand runs only when the left is null, so a cast or assignment it proves
            // must not become a fact of the value that took the left operand.
            let rhs_scope = scope.child(ScopeKind::Block);
            // The right operand runs only when the left one produced null, so a stable left
            // operand is known to hold null there (`x ?: x!!` asserts a value that is null).
            if let Some(path) = self.expr_access_path(lhs) {
                if self.stable_path_ty(scope, &path, self.span(lhs)).is_some() {
                    self.apply_narrowing_unchecked(&rhs_scope, &path, Ty::nullable(Ty::Nothing));
                }
            }
            let rt = match conditional_expected {
                Some(ty) => self.expr_expected(&rhs_scope, rhs, ty),
                // The bottom type contributes no constraint to the other branch. In particular,
                // `null ?: run { statement }` must infer `run` from its lambda as `Unit`; forcing
                // the non-null form of `Null` (`Nothing`) into the RHS instead asks the lambda to
                // return `Nothing` and rejects every normally-completing statement.
                None if lt == Ty::Nothing || self.branch_result_is_open(lhs) => {
                    self.expr(&rhs_scope, rhs)
                }
                // The fallback is the elvis call's second argument: typed open, then fitted to the
                // left's type variable, so integer constants and lambda results take the left's
                // type whatever syntax the fallback has.
                None => {
                    let open = self.expr(&rhs_scope, rhs);
                    self.fit_fallback_to_left(&rhs_scope, rhs, lt, open)
                }
            };
            let fixed = self.expectation_fixes_branches(scope, e, conditional_expected);
            let rhs_evidence = self.branch_sibling_type(rhs, rt);
            let lt0 = self.rebind_conditional_branch(lhs, rhs_evidence, lt0, fixed, |c, exp| {
                c.expr_expected(scope, lhs, exp)
            });
            // Each branch is an argument of the elvis operator's own generic call, so a projected
            // value it yields is captured where that branch is evaluated.
            let lt0 = self.capture_value(scope, lhs, lt0);
            lt = lt0.not_null_operator_result(self.file.language.reference);
            let lhs_evidence = self.branch_sibling_type(lhs, lt);
            let rt = self.rebind_conditional_branch(rhs, lhs_evidence, rt, fixed, |c, exp| {
                c.expr_expected(&rhs_scope, rhs, exp)
            });
            let rt = self.capture_value(scope, rhs, rt);
            // The elvis value when lhs is non-null: a nullable-primitive lhs (`Int?`) unwraps to its
            // unboxed primitive, while an ordinary nullable reference `T?` unwraps to `T`.
            crate::trace_compiler!(
                "resolve",
                "elvis expression={e:?} lhs={lt0:?} non_null_lhs={lt:?} rhs={rt:?} expected={expected:?}"
            );
            let result = if rt == Ty::Nothing {
                // `x ?: return` (or throw/break/continue/a `Nothing` call): completing the elvis
                // proves a stable `x` non-null for the code that follows, exactly like an
                // `if (x == null) return` guard — the same machinery (`null_check_narrowings`)
                // covers plain names, property paths (`a.b ?: return` narrows `a.b`), and
                // SAFE-CALL left sides (`u?.f ?: return` proves the root `u` non-null).
                // Unsigned stays unnarrowed because its value-box unbox to `kotlin.UInt` is
                // not modeled.
                self.apply_non_null_left_operand(scope, scope, lhs);
                // A nullable type parameter's value is `T & Any`, not the parameter whose bound
                // admits null, so a generic call needing a non-null argument accepts it.
                let result = match lt0.kind() {
                    TyKind::Nullable(inner) if !inner.is_ty_param() => inner,
                    _ => lt,
                };
                self.record_flexible_alias(e, lhs, true);
                self.publish_conditional_intersection(e, [(lhs, result)], result);
                result
            } else if lt == Ty::Null
                || matches!(lt0.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing)
            {
                self.record_flexible_alias(e, rhs, false);
                self.publish_conditional_intersection(e, [(rhs, rt)], rt);
                rt
            } else {
                // Both operands are edges into the continuation: the left one when its value was
                // non-null, the right one after the operand ran. What they both prove holds after
                // the elvis (`x ?: x!!` leaves `x` non-null on either edge).
                let lhs_flow = {
                    let lhs_scope = scope.child(ScopeKind::Block);
                    self.apply_non_null_left_operand(scope, &lhs_scope, lhs);
                    CompletedFlow::capture(self, &lhs_scope)
                };
                let mut flows = vec![lhs_flow];
                if self.completed_normally(rhs) {
                    flows.push(CompletedFlow::capture(self, &rhs_scope));
                }
                CompletedFlow::publish_common(self, scope, &flows);
                let joined = conditional_branch::join_adapted_branches(
                    self,
                    scope,
                    conditional_expected,
                    conditional_branch::BranchValue {
                        expression: lhs,
                        ty: lt,
                    },
                    conditional_branch::BranchValue {
                        expression: rhs,
                        ty: rt,
                    },
                    e,
                );
                self.record_flexible_join(e, [lhs, rhs], joined, true);
                self.publish_conditional_intersection(e, [(lhs, lt), (rhs, rt)], joined);
                joined
            };
            self.complete_conditional_branches(
                scope,
                e,
                conditional_expected,
                result,
                [(lhs, lt), (rhs, rt)],
            );
            result
        };
        self.set(e, t)
    }

    /// Re-solve an open fallback against the left operand's type when its own result cannot be
    /// the elvis result, as the elvis call's one type variable takes both operands' bounds. A
    /// fallback that cannot take the left's type (`n ?: i` with an `Int` beside a `Long?`) keeps
    /// its own type and joins with the left's.
    fn fit_fallback_to_left(
        &mut self,
        scope: &CheckerScope<'_>,
        rhs: ExprId,
        left: Ty,
        open: Ty,
    ) -> Ty {
        if open == Ty::Error || self.receiver_is_assignable(open, Ty::nullable(left)) {
            return open;
        }
        let diagnostics = self.diags.diags.len();
        let fitted = self.expr_expected(scope, rhs, left);
        if fitted != Ty::Error && self.diags.diags.len() == diagnostics {
            return fitted;
        }
        self.diags.diags.truncate(diagnostics);
        self.expr(scope, rhs)
    }

    /// What a non-null value of the left operand proves, recorded on `target`: a stable `x` is
    /// non-null for the code that runs with the left operand's value. Unsigned stays unnarrowed
    /// because its value-box unbox to `kotlin.UInt` is not modeled.
    fn apply_non_null_left_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        target: &CheckerScope<'_>,
        lhs: ExprId,
    ) {
        let mut proven = Vec::new();
        let mut declined = Vec::new();
        self.null_check_narrowings(scope, lhs, &mut proven, &mut declined);
        proven.retain(|(_, ty)| !ty.is_unsigned());
        self.apply_narrowings(target, &proven, &declined, false);
    }
}
