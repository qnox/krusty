//! `if` expression checking and continuation-flow publication.

use crate::ast::{BinOp, Expr, ExprId};
use crate::diag::Span;
use crate::types::Ty;

use super::receiver_flow::CompletedFlow;
use super::scope::ScopeKind;
use super::{conditional_branch, control_flow_join, Checker, CheckerScope, Wanted};

impl Checker<'_> {
    /// Check an `if` branch with its condition narrowings.
    ///
    /// The returned read types line up with [`Self::stable_local_vars`] of the continuation: the
    /// type each stable `var` has at the end of this edge.
    fn if_branch_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        cond: ExprId,
        branch: ExprId,
        then: bool,
        wanted: Wanted,
        joined: bool,
    ) -> (Ty, Vec<Ty>, Vec<Vec<Ty>>, CompletedFlow) {
        let locals = self.stable_local_vars(scope);
        let declared = locals
            .iter()
            .map(|local| local.declared)
            .collect::<Vec<_>>();
        let entry_reads = self.local_edge_reads(scope, &locals, &declared);
        let (casts, declined) = self.condition_narrowings(scope, cond, then);
        let compound = matches!(self.file.expr(cond), Expr::Binary { op, .. } if *op
            == if then { BinOp::And } else { BinOp::Or });
        let branch_scope = scope.child(ScopeKind::Block);
        let scope = &branch_scope;
        self.apply_narrowings(scope, &casts, &declined, compound);
        self.apply_condition_exclusions(scope, cond, then);
        // `if (this is B)` narrows the implicit receiver to `B` for the branch body.
        let ty = self.with_this_narrow(self.this_is_narrowing(scope, cond, !then), |c| {
            let actual = c.joined_branch_result(scope, branch, wanted, joined);
            let Some(expected) = wanted.expected else {
                return actual;
            };
            // A branch read may expose one projection of a proven intersection even though the
            // conditional's context asks for another. `v: T` in the false branch of `v !is A`
            // reads as `A`, but the same value is still `T`; project it while this branch's lexical
            // flow frame is alive so the enclosing join does not widen `T & A` to `Any?`.
            let projected = match c.declared_branch_read(scope, branch, actual, expected) {
                Some(declared) => {
                    if declared != actual {
                        c.record_branch_flow_type(branch, actual);
                    }
                    declared
                }
                None => c.recorded_branch_type_for_expected(scope, branch, actual, expected),
            };
            if projected != actual {
                // The numeric conversion already records the adaptation. The arithmetic
                // expression keeps its operand width, so `2147483647 + 1` wraps as `Int`
                // before that conversion becomes `Long`. Rewriting the expression type
                // would fold the same addition in 64 bits.
                let keeps_operand_width = c
                    .selected_numeric_conversions
                    .get(&branch)
                    .is_some_and(|target| *target == expected)
                    && c.integer_constant_provenance(branch).is_some();
                if keeps_operand_width {
                    projected
                } else {
                    c.set(branch, projected)
                }
            } else {
                actual
            }
        });
        let reads = self.local_edge_reads(scope, &locals, &entry_reads);
        let intersections = self.local_edge_intersections(scope, &locals);
        let flow = CompletedFlow::capture(self, scope);
        (ty, reads, intersections, flow)
    }

    /// `INVALID_IF_AS_EXPRESSION`, at the `if` keyword.
    fn report_invalid_if_as_expression(&mut self, e: ExprId) {
        let keyword = self.span(e);
        self.diags.error_named(
            Span::new(keyword.lo, keyword.lo + 2),
            crate::diag::names::INVALID_IF_AS_EXPRESSION,
            "'if' must have both main and 'else' branches when used as an expression.",
        );
    }

    pub(super) fn expr_inner_if(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        wanted: Wanted,
    ) -> Ty {
        let &Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } = self.file.expr(e)
        else {
            unreachable!("expr_inner_if is dispatched on an `if`");
        };
        let t = {
            let then_is_missing = matches!(
                self.file.expr(e),
                Expr::If {
                    then_is_missing: true,
                    ..
                }
            );
            if then_is_missing && else_branch.is_some() && self.file.used_as_expression(e) {
                self.report_invalid_if_as_expression(e);
            }
            let ct = self.expr(scope, cond);
            self.expect_assignable(Ty::Boolean, ct, self.span(cond), "if condition");
            let entry = scope.flow_snapshot();
            let locals = self.stable_local_vars(scope);
            let declared = locals
                .iter()
                .map(|local| local.declared)
                .collect::<Vec<_>>();
            let entry_reads = self.local_edge_reads(scope, &locals, &declared);
            let (tt, then_reads, then_intersections, mut then_flow) = self.if_branch_ty(
                scope,
                cond,
                then_branch,
                true,
                wanted,
                else_branch.is_some(),
            );
            let mut then_exit = self.take_local_flow_exit(
                scope,
                &entry,
                then_reads,
                then_intersections,
                self.normal_completion(then_branch),
            );
            match else_branch {
                Some(eb) => {
                    let (et, else_reads, else_intersections, mut else_flow) =
                        self.if_branch_ty(scope, cond, eb, false, wanted, true);
                    let mut else_exit = self.take_local_flow_exit(
                        scope,
                        &entry,
                        else_reads,
                        else_intersections,
                        self.normal_completion(eb),
                    );
                    let fixed = self.expectation_fixes_branches(scope, e, wanted.expected);
                    let else_evidence = self.branch_sibling_type(eb, et);
                    let tt = self.rebind_conditional_branch(
                        then_branch,
                        else_evidence,
                        tt,
                        fixed,
                        |c, exp| {
                            let (ty, reads, intersections, flow) = c.if_branch_ty(
                                scope,
                                cond,
                                then_branch,
                                true,
                                Wanted {
                                    expected: Some(exp),
                                    value_required: wanted.value_required,
                                },
                                true,
                            );
                            then_exit = c.take_local_flow_exit(
                                scope,
                                &entry,
                                reads,
                                intersections,
                                c.normal_completion(then_branch),
                            );
                            then_flow = flow;
                            ty
                        },
                    );
                    let then_evidence = self.branch_sibling_type(then_branch, tt);
                    let et =
                        self.rebind_conditional_branch(eb, then_evidence, et, fixed, |c, exp| {
                            let (ty, reads, intersections, flow) = c.if_branch_ty(
                                scope,
                                cond,
                                eb,
                                false,
                                Wanted {
                                    expected: Some(exp),
                                    value_required: wanted.value_required,
                                },
                                true,
                            );
                            else_exit = c.take_local_flow_exit(
                                scope,
                                &entry,
                                reads,
                                intersections,
                                c.normal_completion(eb),
                            );
                            else_flow = flow;
                            ty
                        });
                    let result = conditional_branch::join_adapted_branches(
                        self,
                        scope,
                        wanted.expected,
                        conditional_branch::BranchValue {
                            expression: then_branch,
                            ty: tt,
                        },
                        conditional_branch::BranchValue {
                            expression: eb,
                            ty: et,
                        },
                        e,
                    );
                    self.record_flexible_join(e, [then_branch, eb], result, false);
                    self.record_conditional_flow_type(e, [(then_branch, tt), (eb, et)]);
                    self.complete_conditional_branches(
                        scope,
                        e,
                        wanted.expected,
                        result,
                        [(then_branch, tt), (eb, et)],
                    );
                    self.publish_joined_local_flow(
                        scope,
                        &locals,
                        &entry_reads,
                        &[then_exit, else_exit],
                    );
                    let mut flows = Vec::new();
                    if self.completed_normally(then_branch) {
                        flows.push(then_flow);
                    }
                    if self.completed_normally(eb) {
                        flows.push(else_flow);
                    }
                    CompletedFlow::publish_common(self, scope, &flows);
                    result
                }
                None => {
                    self.record_flexible_join(e, std::iter::empty(), Ty::Unit, false);
                    self.report_unbound_conditional_branch(scope, then_branch);
                    if self.file.used_as_expression(e) {
                        self.report_invalid_if_as_expression(e);
                    }
                    let (false_reads, false_intersections) =
                        self.implicit_false_edge_state(scope, cond, &locals, &entry_reads);
                    let else_exit = control_flow_join::LocalFlowExit {
                        completes: true,
                        parent_flow: entry.clone(),
                        reads: false_reads,
                        intersections: false_intersections,
                    };
                    self.publish_joined_local_flow(
                        scope,
                        &locals,
                        &entry_reads,
                        &[then_exit, else_exit],
                    );
                    Ty::Unit
                }
            }
        };
        if let Some(else_branch) = else_branch {
            self.publish_conditional_intersection(
                e,
                [
                    (then_branch, self.expr_types[then_branch.0 as usize]),
                    (else_branch, self.expr_types[else_branch.0 as usize]),
                ],
                t,
            );
        } else {
            self.inferred_expression_intersections.remove(&e);
        }
        self.set(e, t)
    }
}
