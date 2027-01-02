//! Elvis-expression typing, sibling completion, and checked result-value publication.

use super::receiver_flow::CompletedFlow;
use super::*;
use crate::types::TyKind;

impl Checker<'_> {
    /// kotlinc types an elvis that stands as a call's value argument at the parameter's type when
    /// that type is fixed, so each of its operands converts to it where it produces the value.
    pub(super) fn is_fixed_formal_argument(
        &self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        expected: Option<Ty>,
    ) -> bool {
        let Some(expected) = expected.filter(|_| self.checked_call_argument.open_formal != Some(e))
        else {
            return false;
        };
        let mut frames = self.conditional_flow.expectation_frames.iter().rev();
        frames.next();
        (self.checked_call_argument.committing == Some(e)
            || frames.next().is_some_and(|frame| {
                matches!(self.file.expr(frame.expression()), Expr::Call { args, .. } if args.contains(&e))
            }))
            && Self::type_is_lexically_fixed(scope, expected)
    }

    pub(super) fn expr_inner_elvis(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        expected: Option<Ty>,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Ty {
        let t = {
            // An elvis that is itself a fallback (`a ?: b ?: c`) is only hinted: the hint types
            // its left operand, and it is otherwise typed as an elvis without an expectation.
            let hint = expected.filter(|_| self.checking_under_lower_bound());
            let conditional_expected =
                conditional_branch::usable_expected(scope, expected).filter(|_| hint.is_none());
            // Both operands are arguments of the elvis operator's one generic call, so a declared
            // expectation of the elvis constrains each of them the way a declaration's own type
            // constrains a lone call (`val r: Wide = a?.let { if (c) A() else B() } ?: B()` types
            // `let`'s result as `Wide`).
            let declared_by_frame = conditional_expected.is_some()
                && self
                    .conditional_flow
                    .expectation_frames
                    .last()
                    .is_some_and(|frame| frame.expression() == e && frame.is_declared());
            let declared =
                declared_by_frame || self.is_fixed_formal_argument(scope, e, conditional_expected);
            let lt0 = match conditional_expected.or(hint) {
                // The left branch is observed only after an implicit null test. Its NON-null value
                // must fit the enclosing expectation, but the expression itself may return null;
                // therefore `String` contextually types the left as `String?`. Passing the exact
                // non-null expectation into a generic call prematurely constrained its result and
                // rejected valid shapes such as `nullable.let(::nullableResult) ?: fallback`.
                Some(ty) if declared_by_frame => self.expr_declared(scope, lhs, Ty::nullable(ty)),
                Some(ty) => self.expr_expected(scope, lhs, Ty::nullable(ty)),
                None => self.expr(scope, lhs),
            };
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
                Some(ty) if declared_by_frame => self.expr_declared(&rhs_scope, rhs, ty),
                Some(ty) => self.expr_expected(&rhs_scope, rhs, ty),
                // The left operand is only a lower bound of the result: its non-null type hints at
                // what the fallback leaves open. The bottom type contributes no constraint, so
                // `null ?: run { statement }` infers `run` from its lambda as `Unit`.
                None => {
                    let left = lt0.not_null_operator_result(self.file.language.reference);
                    let ty = if left == Ty::Nothing || self.branch_result_is_open(lhs) {
                        self.expr(&rhs_scope, rhs)
                    } else {
                        self.elvis_fallback(&rhs_scope, rhs, left)
                    };
                    self.check_declared_unit_value(&rhs_scope, rhs, rhs)
                        .unwrap_or(ty)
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
            // The non-null left operand constrains an otherwise underdetermined generic fallback:
            // `map[key] ?: emptyList()` infers the element type from `map[key]` through the rebind
            // below.
            let lt = lt0.not_null_operator_result(self.file.language.reference);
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
                let result = conditional_branch::declared_conditional_result(
                    self,
                    e,
                    fixed.filter(|_| declared_by_frame && self.is_assigned(e)),
                    result,
                    conditional_branch::ConditionalAssignmentFlow::PreserveJoined,
                );
                self.record_flexible_alias(e, lhs, true);
                self.publish_conditional_intersection(scope, e, [(lhs, result)], result);
                result
            } else if lt == Ty::Null
                || matches!(lt0.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing)
            {
                let result = conditional_branch::declared_conditional_result(
                    self,
                    e,
                    fixed,
                    rt,
                    conditional_branch::ConditionalAssignmentFlow::DeclaredOnly,
                );
                self.record_flexible_alias(e, rhs, false);
                self.publish_conditional_intersection(scope, e, [(rhs, rt)], result);
                result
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
                // A left operand cast to an unrelated nullable type joined at its declared type,
                // which the null test reads with no cast.
                if lt0.is_nullable() && !self.smart_cast_intersection(scope, lhs).is_empty() {
                    self.record_unnarrowed_argument(scope, lhs, lt0, Ty::nullable(joined));
                }
                // A constant fallback takes the type the join adapted it to (`n ?: if (c) 0 else 1`
                // is `Long`), so the literals under it are that type's constants.
                let adapted = conditional_branch::adapted_branch_types(
                    self,
                    scope,
                    (e, conditional_expected),
                    &[(lhs, lt), (rhs, rt)],
                );
                if adapted[1] != rt {
                    self.expr_expected(&rhs_scope, rhs, adapted[1]);
                }
                // kotlinc completes the elvis at a wider declared type (`x = a ?: B()` with `x: I`),
                // but a declared type that only adds nullability to the join leaves the elvis typed
                // as its join, converted where it is used.
                let completed = conditional_branch::declared_conditional_result(
                    self,
                    e,
                    fixed.filter(|_| declared_by_frame),
                    joined,
                    conditional_branch::ConditionalAssignmentFlow::PreserveJoined,
                );
                let result = if completed == Ty::nullable(joined) {
                    joined
                } else {
                    completed
                };
                self.record_flexible_join(e, [lhs, rhs], result, true);
                self.publish_conditional_intersection(scope, e, [(lhs, lt), (rhs, rt)], result);
                result
            };
            self.complete_conditional_branches(
                scope,
                e,
                conditional_expected,
                result,
                [(lhs, lt), (rhs, rt)],
            );
            // An expectation that reaches the elvis types it, so each operand converts to that
            // type where it produces the value.
            // A conditional's branch is converted to the conditional's type once, as a whole, so
            // only an elvis the expectation reaches directly (or through another elvis) is typed
            // at it.
            let direct = self
                .conditional_flow
                .expectation_frames
                .iter()
                .rev()
                .nth(1)
                .is_none_or(|frame| {
                    !matches!(
                        self.file.expr(frame.expression()),
                        Expr::If { .. } | Expr::When { .. } | Expr::Try { .. }
                    )
                });
            match fixed {
                Some(wide)
                    if direct
                        && declared
                        // A parameter's type reaches the elvis as a bound on its type variable; an
                        // operand that is already closed leaves the join its own type, and only
                        // an open call (`emptyList()`) is solved at the parameter's type. Operands
                        // that need a join between them keep it, and the parameter's type then
                        // converts the whole elvis once.
                        && (declared_by_frame
                            || (lt.non_null() == rt
                                && self.argument_uses_context_only_result(scope, rhs)))
                        && rt != Ty::Nothing
                        && result != wide
                        && !result.is_platform_nullable()
                        && !result.is_nullable()
                        && !wide.is_nullable()
                        && result.is_reference()
                        && matches!(wide.kind(), TyKind::Obj(..))
                        && self.receiver_is_assignable(result, wide) =>
                {
                    wide
                }
                _ => result,
            }
        };
        self.set(e, t)
    }

    /// The fallback's type when the elvis has no expected type of its own. The left value is only
    /// a lower bound of the elvis result: its non-null type `left` types what the fallback leaves
    /// open (a literal, a type argument, a lambda's parameters) and never rejects what the
    /// fallback produces (`map[key] ?: run { count = 1 }` is `Any`). The fallback is checked once.
    fn elvis_fallback(&mut self, scope: &CheckerScope<'_>, rhs: ExprId, left: Ty) -> Ty {
        self.expected_provenance.lower_bound = true;
        self.expr_expected(scope, rhs, left)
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
