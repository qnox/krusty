//! `when` exhaustiveness: the branches a `when` without an `else` still misses over a sealed,
//! enum, or `Boolean` subject, and the diagnostic naming them.

use super::for_loop_iteration::RuntimeFunction;
use super::receiver_flow::ReceiverNarrowing;
use super::scope::{FlowExclusion, PathRoot};
use super::{
    conditional_branch, control_flow_join, Checker, CheckerScope, CompletedFlow,
    DeclinedFlowNarrowing, ExprLowering, NarrowPath, ScopeKind, Wanted,
};
use crate::ast::{Expr, ExprId, WhenArm, WhenCondition};
use crate::diag::{names, Span};
use crate::fx_hash::HashSet;
use crate::kotlin_version::KotlinVersion;
use crate::types::{wk, Ty, TyKind, TypeName};

/// The `when`s the checker proved exhaustive, by an `else` or by covering their subject, and the
/// failure kotlinc's fir2ir builds as the implicit `else` of a subject `when` without one.
#[derive(Clone, Debug, Default)]
pub(super) struct ExhaustiveWhens {
    whens: HashSet<ExprId>,
    /// Exhaustive subject `when`s without an `else` eligible to pass their subject to the
    /// failure helper, if the selected libraries provide it.
    failing_with_subject: HashSet<ExprId>,
    /// That function as resolution selected it, once for the file. `None` when the provider
    /// declares no applicable one.
    subject_failure: Option<RuntimeFunction>,
}

impl ExhaustiveWhens {
    pub(super) fn contains(&self, when: &ExprId) -> bool {
        self.whens.contains(when)
    }
}

impl Checker<'_> {
    /// The type of one `when` condition, checked where `scope` stands. Subject predicates
    /// (`is`, `in`, and their negations) are complete Boolean tests, not values to compare with
    /// the subject through `==`.
    fn when_condition_type(
        &mut self,
        scope: &CheckerScope<'_>,
        subject: Option<Ty>,
        condition: WhenCondition,
    ) -> Ty {
        let cnd = condition.expression();
        match (subject, condition.is_predicate()) {
            // A call's result is typed as an `==` operand is: the subject's type binds it only
            // where the call can take that expectation, so a generic `run { "yes" }` stays
            // `String`. Literals and names keep the expectation the plans are recorded against.
            (Some(subject), false) if matches!(self.file.expr(cnd), Expr::Call { .. }) => {
                self.equality_operand_type(scope, subject, cnd)
            }
            (Some(subject), false) => {
                // A literal is typed by the scalar a bound names, wherever it is written among
                // them, and by the first bound when none does.
                let bounds = self.when_subject_bounds(subject);
                let expected = bounds
                    .iter()
                    .map(|bound| bound.non_null())
                    .find(|bound| bound.is_builtin_scalar())
                    .or_else(|| bounds.first().map(|bound| bound.non_null()))
                    .unwrap_or(subject);
                self.expr_expected(scope, cnd, expected)
            }
            _ => self.expr(scope, cnd),
        }
    }

    pub(super) fn expr_inner_when(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        branch_wanted: Wanted,
    ) -> Ty {
        let Expr::When {
            subject,
            arms,
            keyword_span,
            ..
        } = self.file.expr(e).clone()
        else {
            unreachable!("expr_inner_when is dispatched on a `when`");
        };
        let Wanted { expected, .. } = branch_wanted;
        let value_required = branch_wanted.value_required;
        let used_as_expression = self.file.used_as_expression(e);
        let t = {
            let subj_ty = subject.map(|s| self.expr(scope, s));
            let platform_subject = self.nullable_platform_when_subject(scope, subject.zip(subj_ty));
            struct ArmResult {
                body: ExprId,
                ty: Ty,
                fallthrough_casts: Vec<(NarrowPath, Ty)>,
                fallthrough_declined: Vec<DeclinedFlowNarrowing>,
                arm_casts: Vec<(NarrowPath, Ty)>,
                arm_declined: Vec<DeclinedFlowNarrowing>,
                written_bindings: HashSet<u32>,
                this_narrow: Option<ReceiverNarrowing>,
            }
            let mut arm_results = Vec::with_capacity(arms.len());
            let has_else = arms.iter().any(|arm| arm.conditions.is_empty());
            // A `when` may have at most one `else` branch (kotlinc rejects a second one).
            if arms.iter().filter(|a| a.conditions.is_empty()).count() > 1 {
                self.diags.error(
                    self.span(e),
                    "'when' expression must contain at most one 'else' branch".to_string(),
                );
            }
            // A later subjectless arm runs only when every earlier arm's conditions were false.
            // Carry those false-branch facts into its conditions and body. Arms are alternative
            // edges, so each one is checked from the `when`'s entry facts; a write in an earlier
            // arm must not leak into a later arm.
            // The first condition is evaluated on every path, so what evaluating it proves (a
            // `!!`, a smart-casting call) holds in every arm and after the `when`: it is checked
            // in the `when`'s own scope, ahead of the facts the arms start from.
            let first_condition = arms
                .first()
                .and_then(|arm| arm.conditions.first())
                .map(|&first| (first, self.when_condition_type(scope, subj_ty, first)));
            let entry = scope.flow_snapshot();
            let locals = self.stable_local_vars(scope);
            let declared = locals
                .iter()
                .map(|local| local.declared)
                .collect::<Vec<_>>();
            let entry_reads = self.local_edge_reads(scope, &locals, &declared);
            let entry_intersections = self.local_edge_intersections(scope, &locals);
            let mut arm_exits = Vec::with_capacity(arms.len());
            let mut fallthrough_casts: Vec<(NarrowPath, Ty)> = Vec::new();
            let mut fallthrough_declined: Vec<DeclinedFlowNarrowing> = Vec::new();
            let mut condition_written_bindings: HashSet<u32> = HashSet::default();
            let mut completing_flows = Vec::new();
            let strip_written = |casts: &mut Vec<(NarrowPath, Ty)>, written: &HashSet<u32>| {
                if !written.is_empty() {
                    casts.retain(|(path, _)| {
                        !matches!(path.root, PathRoot::Value(id) if written.contains(&id))
                    });
                }
            };
            for arm in &arms {
                let mut incoming_fallthrough_casts = fallthrough_casts.clone();
                let incoming_fallthrough_declined = fallthrough_declined.clone();
                // Keep accumulated false-branch facts in the arm's child scope. Subject-form
                // equality conditions need this too: after a `null` arm fails, a stable nullable
                // subject is non-null in every later condition and in `else`.
                let arm_scope = scope.child(ScopeKind::Block);
                self.apply_narrowings(&arm_scope, &fallthrough_casts, &fallthrough_declined, false);
                self.clear_written_when_bindings(&arm_scope, &condition_written_bindings);
                let cond_scope = &arm_scope;
                for &condition in &arm.conditions {
                    let cnd = condition.expression();
                    let is_predicate = condition.is_predicate();
                    let ct = match first_condition {
                        Some((first, ct)) if first.expression() == cnd => ct,
                        _ => self.when_condition_type(cond_scope, subj_ty, condition),
                    };
                    self.record_when_condition_subject_plan(
                        cond_scope, cnd, subject, subj_ty, condition, ct,
                    );
                    match subj_ty {
                        // A type-test arm (`is T`) compares by `instanceof`, not `==` — no
                        // comparability constraint (it already validated its own operand/target).
                        Some(_) if is_predicate => {}
                        // subject form: condition must be comparable to the subject.
                        // `null` is always a valid condition (the branch simply never matches
                        // for non-nullable subjects; it may match for nullable ones).
                        Some(st)
                            if ct != Ty::Null
                                && st != Ty::Error
                                && ct != Ty::Error
                                && !self.when_values_comparable(st, ct) =>
                        {
                            self.diags.error(
                                self.span(cnd),
                                format!(
                                    "when condition type '{}' is not comparable to subject '{}'",
                                    ct.source_name(),
                                    st.source_name()
                                ),
                            );
                        }
                        // subjectless form: condition must be Boolean
                        None => self.expect_assignable(
                            Ty::Boolean,
                            ct,
                            self.span(cnd),
                            "when condition",
                        ),
                        _ => {}
                    }
                }
                if subject.is_some() {
                    for &condition in &arm.conditions {
                        self.collect_direct_written_bindings(
                            condition.expression(),
                            &mut condition_written_bindings,
                        );
                    }
                }
                let proof_site = arm
                    .conditions
                    .iter()
                    .map(|condition| self.span(condition.expression()).hi)
                    .max()
                    .map(|hi| Span { lo: hi, hi })
                    .unwrap_or(keyword_span);
                // Accumulate this arm's false-branch facts for every later arm. Conditions joined
                // by commas are alternatives, so reaching the next arm means each one was false.
                if arm.guard.is_none() {
                    let (mut casts, mut declined) = self.when_fallthrough_narrowings(
                        cond_scope,
                        subject,
                        &arm.conditions,
                        proof_site,
                    );
                    fallthrough_casts.append(&mut casts);
                    fallthrough_declined.append(&mut declined);
                }
                // A single condition establishes its true-branch facts in the arm body. Conditions
                // separated by commas are alternatives: only what every one of them proves holds.
                let (mut arm_casts, mut arm_declined) = match arm.conditions.as_slice() {
                    [condition] => self.when_condition_narrowings(
                        cond_scope, subject, *condition, true, proof_site,
                    ),
                    conditions => self
                        .when_alternative_narrowings(cond_scope, subject, conditions, proof_site),
                };
                if subject.is_some() && !condition_written_bindings.is_empty() {
                    strip_written(&mut fallthrough_casts, &condition_written_bindings);
                    strip_written(&mut incoming_fallthrough_casts, &condition_written_bindings);
                    strip_written(&mut arm_casts, &condition_written_bindings);
                }
                // `when (this) { is B -> … }` narrows the implicit receiver to `B` in that arm's
                // body (the `when`-subject analog of `if (this is B)`).
                let arm_this_narrow = match arm.conditions.as_slice() {
                    [condition] => {
                        self.this_is_narrowing(cond_scope, condition.expression(), false)
                    }
                    _ => None,
                };
                let (bt, arm_this_narrow) = {
                    let scope = &arm_scope;
                    if subject.is_some() {
                        self.clear_written_when_bindings(scope, &condition_written_bindings);
                    }
                    self.apply_narrowings(scope, &arm_casts, &arm_declined, false);
                    self.with_this_narrow(arm_this_narrow, |c| {
                        let mut this_narrow = arm_this_narrow;
                        if let Some(guard) = arm.guard {
                            let mut guarded = c.checked_when_guard(scope, guard);
                            arm_casts.append(&mut guarded.casts);
                            arm_declined.append(&mut guarded.declined);
                            this_narrow = guarded.this_narrow.or(this_narrow);
                        }
                        let body = c.with_this_narrow(this_narrow, |c| {
                            let actual =
                                c.joined_branch_result(scope, arm.body, branch_wanted, has_else);
                            c.branch_result_for_expected(scope, arm.body, actual, expected)
                        });
                        (body, this_narrow)
                    })
                };
                if self.completed_normally(arm.body) {
                    completing_flows.push(CompletedFlow::capture(self, &arm_scope));
                }
                arm_results.push(ArmResult {
                    body: arm.body,
                    ty: bt,
                    fallthrough_casts: incoming_fallthrough_casts,
                    fallthrough_declined: incoming_fallthrough_declined,
                    arm_casts,
                    arm_declined,
                    written_bindings: condition_written_bindings.clone(),
                    this_narrow: arm_this_narrow,
                });
                let reads = self.local_edge_reads(&arm_scope, &locals, &entry_reads);
                let intersections = self.local_edge_intersections(&arm_scope, &locals);
                arm_exits.push(self.take_local_flow_exit(
                    scope,
                    &entry,
                    reads,
                    intersections,
                    self.normal_completion(arm.body),
                ));
            }
            // Recheck a symbolic generic call against the other arms; conditions and guards stay fixed.
            let fixed = self.expectation_fixes_branches(scope, e, expected);
            if arm_results.len() >= 2 {
                for i in 0..arm_results.len() {
                    let branches = arm_results
                        .iter()
                        .map(|record| (record.body, record.ty))
                        .collect::<Vec<_>>();
                    let Some(sibling) = self.conditional_sibling_evidence(&branches, i) else {
                        continue;
                    };
                    let record = &arm_results[i];
                    let body = record.body;
                    let current = record.ty;
                    let fallthrough_casts = record.fallthrough_casts.clone();
                    let fallthrough_declined = record.fallthrough_declined.clone();
                    let arm_casts = record.arm_casts.clone();
                    let arm_declined = record.arm_declined.clone();
                    let written_bindings = record.written_bindings.clone();
                    let this_narrow = record.this_narrow;
                    let mut replaced_exit = None;
                    let rebound =
                        self.rebind_conditional_branch(body, sibling, current, fixed, |c, exp| {
                            let (ty, reads, intersections, completes) = {
                                let arm_scope = scope.child(ScopeKind::Block);
                                c.apply_narrowings(
                                    &arm_scope,
                                    &fallthrough_casts,
                                    &fallthrough_declined,
                                    false,
                                );
                                c.apply_narrowings(&arm_scope, &arm_casts, &arm_declined, false);
                                c.clear_written_when_bindings(&arm_scope, &written_bindings);
                                let ty = c.with_this_narrow(this_narrow, |c2| {
                                    let actual =
                                        c2.expr_result(&arm_scope, body, Some(exp), value_required);
                                    c2.branch_result_for_expected(
                                        &arm_scope, body, actual, expected,
                                    )
                                });
                                let reads = c.local_edge_reads(&arm_scope, &locals, &entry_reads);
                                let intersections = c.local_edge_intersections(&arm_scope, &locals);
                                (ty, reads, intersections, c.normal_completion(body))
                            };
                            replaced_exit = Some(c.take_local_flow_exit(
                                scope,
                                &entry,
                                reads,
                                intersections,
                                completes,
                            ));
                            ty
                        });
                    arm_results[i].ty = rebound;
                    if let Some(exit) = replaced_exit {
                        arm_exits[i] = exit;
                    }
                }
            }
            let result = conditional_branch::join_results(
                self,
                scope,
                (e, expected),
                arm_results.iter().map(|record| (record.ty, record.body)),
            );
            self.record_conditional_flow_type(
                e,
                arm_results.iter().map(|record| (record.body, record.ty)),
            );
            let result = self.complete_conditional_branches(
                scope,
                e,
                expected,
                result.unwrap_or(Ty::Unit),
                arm_results.iter().map(|record| (record.body, record.ty)),
            );
            let needs_else_for_expect =
                !has_else && subj_ty.is_some_and(|ty| self.is_expect_sealed_subject(ty));
            let missing = if has_else || needs_else_for_expect {
                None
            } else {
                self.when_missing_branches(scope, subject, subj_ty, &arms)
            };
            let exhaustive =
                has_else || missing.as_ref().is_some_and(|branches| branches.is_empty());
            if !exhaustive {
                arm_exits.push(control_flow_join::LocalFlowExit {
                    completes: true,
                    parent_flow: entry.clone(),
                    reads: entry_reads.clone(),
                    intersections: entry_intersections.clone(),
                });
            }
            self.publish_joined_local_flow(scope, &locals, &entry_reads, &arm_exits);
            if exhaustive {
                CompletedFlow::publish_common(self, scope, &completing_flows);
            }
            let result_ty = if exhaustive {
                self.record_exhaustive_when(e, has_else, subject.is_some());
                if !has_else {
                    self.warn_platform_when_without_null(keyword_span, platform_subject, &arms);
                }
                conditional_branch::declared_conditional_result(
                    self,
                    e,
                    fixed,
                    result,
                    conditional_branch::ConditionalAssignmentFlow::PreserveJoined,
                )
            } else if needs_else_for_expect {
                self.diags.error_named(
                    keyword_span,
                    crate::diag::names::NO_ELSE_IN_WHEN,
                    "'when' expression must be exhaustive. Add an 'else' branch ('when' with expect sealed subject cannot be exhaustive without else branch).",
                );
                if used_as_expression {
                    Ty::Error
                } else {
                    Ty::Unit
                }
            } else if used_as_expression {
                self.diags.report_error(
                    keyword_span,
                    crate::diagnostic_wording::no_else_in_when(missing),
                );
                Ty::Error
            } else {
                Ty::Unit
            };
            if exhaustive {
                self.record_flexible_join(
                    e,
                    arm_results.iter().map(|record| record.body),
                    result_ty,
                    false,
                );
                self.publish_conditional_intersection(
                    scope,
                    e,
                    arm_results.iter().map(|record| (record.body, record.ty)),
                    result_ty,
                );
            } else {
                self.record_flexible_join(e, std::iter::empty(), result_ty, false);
                self.inferred_expression_intersections.remove(&e);
            }
            result_ty
        };
        if t != Ty::Error {
            if let Some(function) = expected.filter(|ty| ty.is_fun()) {
                self.callable_reference_types.insert(e, function);
            }
        }
        self.set(e, t)
    }

    fn clear_written_when_bindings(&mut self, scope: &CheckerScope<'_>, written: &HashSet<u32>) {
        for &identity in written {
            scope.forget_paths_rooted_at(&PathRoot::Value(identity));
            self.forget_implied_facts(scope, identity);
            if let Some((name, local)) = self.visible_flow_value(scope, identity) {
                scope.narrow_local(&name, None);
                if local.ty != local.declared_ty {
                    self.declare_narrowing_shadow(scope, &name, local.declared_ty);
                }
            }
        }
    }

    /// Record that the checker proved `when` exhaustive. Without an `else`, a subject `when` under
    /// `+NoWhenBranchMatchedExceptionWithMessage` fails by passing its subject to
    /// `kotlin.internal.throwNoWhenBranchMatchedException`, which this selects from the provider's
    /// declarations the first time a `when` needs it.
    pub(super) fn record_exhaustive_when(
        &mut self,
        when: ExprId,
        has_else: bool,
        has_subject: bool,
    ) {
        self.exhaustive_whens.whens.insert(when);
        if has_else || !has_subject || !self.file.language.no_when_branch_matched_with_subject {
            return;
        }
        if self.exhaustive_whens.failing_with_subject.is_empty() {
            self.exhaustive_whens.subject_failure = self
                .select_runtime_function(
                    wk::kotlin_internal_package(),
                    wk::THROW_NO_WHEN_BRANCH_MATCHED,
                    &[Ty::obj_name(wk::any())],
                )
                .filter(|function| function.result == Ty::Nothing);
        }
        self.exhaustive_whens.failing_with_subject.insert(when);
    }

    /// The entry-flow type and stable exclusions can prove a platform subject non-null even
    /// when its selected value retains its flexible JVM representation.
    pub(super) fn nullable_platform_when_subject(
        &self,
        scope: &CheckerScope<'_>,
        subject: Option<(ExprId, Ty)>,
    ) -> Option<Ty> {
        if self.file.language.reference.release() < KotlinVersion::V2_5_0 {
            return None;
        }
        let (expression, ty) = subject.filter(|(_, ty)| ty.is_platform_nullable())?;
        let non_null = self.expr_access_path(expression).is_some_and(|path| {
            self.lookup_flow_exclusions(scope, &path)
                .contains(&FlowExclusion::Null)
                || self
                    .lookup_path_narrowing(scope, &path)
                    .is_some_and(|narrowed| !narrowed.upper_bound_admits_null())
        });
        (!non_null).then_some(ty)
    }

    /// An exhaustive platform subject still needs a branch that can accept Java nulls.
    pub(super) fn warn_platform_when_without_null(
        &mut self,
        keyword_span: Span,
        subject: Option<Ty>,
        arms: &[WhenArm],
    ) {
        let Some(subject) = subject else {
            return;
        };
        let handles_null = arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .flat_map(|arm| &arm.conditions)
            .any(|condition| {
                let expression = condition.expression();
                match self.file.expr(expression) {
                    Expr::Is {
                        ty, negated: false, ..
                    } if condition.is_predicate() => self
                        .resolved_type_tys
                        .get(&(ty.span.lo, ty.span.hi))
                        .is_some_and(|ty| ty.admits_null()),
                    _ if !condition.is_predicate() => self
                        .expr_types
                        .get(expression.0 as usize)
                        .is_some_and(|ty| *ty == Ty::Null),
                    _ => false,
                }
            });
        if !handles_null {
            let subject = self.diagnostic_type_name(subject, &[subject]);
            self.diags.warning_named(
                keyword_span,
                names::WHEN_SUBJECT_CAN_BE_NULL_IN_JAVA,
                format!("'when' subject of type '{subject}' can be null in Java, but null is not handled in any branch. Consider adding a 'null' branch."),
            );
        }
    }

    /// An actual can add sealed descendants that the common fragment cannot know about. A type
    /// parameter is not itself such a subject, whatever bounds it: kotlinc treats its `when` as any
    /// other non-exhaustive one.
    fn is_expect_sealed_subject(&self, ty: Ty) -> bool {
        use crate::fir::DeclarationFlags;
        if self.when_subject_bounds(ty) != [ty] {
            return false;
        }
        let Some(index) = self.resolved_index else {
            return false;
        };
        ty.non_null()
            .obj_internal()
            .and_then(|classifier| index.classifier_in_source(classifier, Some(self.file_index)))
            .and_then(|declaration| index.declaration_header(declaration))
            .is_some_and(|header| {
                header.flags.has(DeclarationFlags::EXPECT)
                    && header.flags.has(DeclarationFlags::SEALED)
            })
    }

    /// Every sealed descendant of `roots`, transitively (the roots themselves included). A sealed class
    /// may nest a further sealed class, so the hierarchy under a sealed subject is a tree, not a list.
    fn sealed_descendants(&self, roots: &[TypeName]) -> crate::fx_hash::HashSet<TypeName> {
        let mut seen = crate::fx_hash::HashSet::default();
        let mut pending = roots.to_vec();
        while let Some(subclass) = pending.pop() {
            if !seen.insert(subclass) {
                continue;
            }
            if let Some(shape) = self.resolved_type_name(subclass) {
                pending.extend(shape.sealed_subclasses.iter_ids());
            }
        }
        seen
    }

    /// The branches an `else`-less subject `when` lacks, by the first rule that recognizes its
    /// subject: a type check covering the whole subject type, a sealed hierarchy, an enum, or
    /// `Boolean`. `None` when no rule applies; an empty list when the branches are exhaustive.
    pub(super) fn when_missing_branches(
        &self,
        scope: &CheckerScope<'_>,
        subject_expression: Option<ExprId>,
        subject_ty: Option<Ty>,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        // Only a type check is read against a type parameter itself. Otherwise its values have
        // the branches of any one of its bounds, and the ones reported missing are the first
        // bound's. An `expect sealed` bound lends it none: the actual may add subclasses the
        // common fragment cannot name.
        self.when_type_check_missing_branches(subject_ty, arms)
            .or_else(|| {
                let bounds = match subject_ty {
                    Some(subject) => self.when_subject_bounds(subject),
                    None => Vec::new(),
                };
                let through_bounds = subject_ty.is_some_and(|subject| bounds != [subject]);
                let mut first_missing = None;
                for (position, &bound) in bounds.iter().enumerate() {
                    if through_bounds && self.is_expect_sealed_subject(bound) {
                        continue;
                    }
                    let missing = self.when_classifier_missing_branches(
                        scope,
                        subject_expression,
                        bound,
                        arms,
                    );
                    if missing.as_ref().is_some_and(Vec::is_empty) {
                        return missing;
                    }
                    if position == 0 {
                        first_missing = missing;
                    }
                }
                first_missing
            })
    }

    /// The branches a sealed hierarchy, an enum or `Boolean` still lacks for `subject`.
    fn when_classifier_missing_branches(
        &self,
        scope: &CheckerScope<'_>,
        subject_expression: Option<ExprId>,
        subject: Ty,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        let subject = Some(subject);
        self.when_sealed_missing_branches(scope, subject_expression, subject, arms)
            .or_else(|| self.when_enum_missing_branches(scope, subject_expression, subject, arms))
            .or_else(|| {
                self.when_boolean_missing_branches(scope, subject_expression, subject, arms)
            })
    }

    /// A subject `when` whose unguarded `is T` branch accepts every value of the subject's type is
    /// exhaustive: `when (x: Any) { …; is Any -> … }`. The subject's `null` is accepted by `is T?`
    /// or by a `null` branch.
    fn when_type_check_missing_branches(
        &self,
        subject_ty: Option<Ty>,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        let subject = subject_ty?;
        let context = crate::assignable::TyCtx::new();
        let mut covers_null = !subject.is_nullable();
        let mut covers_values = false;
        for condition in arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .flat_map(|arm| &arm.conditions)
        {
            let condition = condition.expression();
            match self.file.expr(condition) {
                Expr::Is {
                    ty, negated: false, ..
                } => {
                    let Some(resolved) = self
                        .resolved_type_tys
                        .get(&(ty.span.lo, ty.span.hi))
                        .copied()
                    else {
                        continue;
                    };
                    if crate::assignable::is_subtype(&context, self, subject.non_null(), resolved) {
                        covers_values = true;
                        covers_null |= resolved.is_nullable();
                    }
                }
                Expr::NullLit => covers_null = true,
                _ => {}
            }
        }
        (covers_values && covers_null).then(Vec::new)
    }

    fn when_sealed_missing_branches(
        &self,
        scope: &CheckerScope<'_>,
        subject_expression: Option<ExprId>,
        subject_ty: Option<Ty>,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        let subject = subject_ty?;
        let internal = subject.non_null().obj_internal()?;
        let shape = self.resolved_type_name(internal)?;
        let mut subclasses = shape.sealed_subclasses.iter_ids().collect::<Vec<_>>();
        crate::trace_compiler!(
            "resolve",
            "sealed when subject={subject:?} classifier={internal} subclasses={subclasses:?}",
        );
        if subclasses.is_empty() {
            return None;
        }
        subclasses.sort_by(|left, right| left.path_cmp(*right));
        // Every sealed descendant, not just the direct ones: an `object` arm may name a subclass of a
        // NESTED sealed class (`sealed class Node { sealed class Leaf : Node() … }`), and that arm still
        // covers part of the hierarchy.
        let descendants = self.sealed_descendants(&subclasses);

        let mut covered = crate::fx_hash::HashSet::default();
        // An enum class under a sealed subject is a leaf covered either by `is E` or by naming every
        // one of its entries.
        let mut covered_entries: crate::fx_hash::HashSet<(TypeName, String)> =
            crate::fx_hash::HashSet::default();
        let mut covers_null = false;
        if let Some(path) = subject_expression.and_then(|subject| self.expr_access_path(subject)) {
            for exclusion in self.lookup_flow_exclusions(scope, &path) {
                match exclusion {
                    FlowExclusion::Classifier(classifier)
                    | FlowExclusion::Singleton(classifier)
                        if descendants.contains(&classifier) =>
                    {
                        covered.insert(classifier);
                    }
                    FlowExclusion::Null => covers_null = true,
                    FlowExclusion::EnumEntry { classifier, name }
                        if descendants.contains(&classifier) =>
                    {
                        covered_entries.insert((classifier, name));
                    }
                    FlowExclusion::Boolean(_) | FlowExclusion::EnumEntry { .. } => {}
                    FlowExclusion::Classifier(_) | FlowExclusion::Singleton(_) => {}
                }
            }
        }
        for condition in arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .flat_map(|arm| &arm.conditions)
        {
            let condition = condition.expression();
            if let Some(entry) = self
                .resolved_enum_entries
                .get(&condition)
                .filter(|entry| descendants.contains(&entry.classifier))
            {
                covered_entries.insert((entry.classifier, entry.name.clone()));
                continue;
            }
            match self.file.expr(condition) {
                Expr::Is {
                    ty, negated: false, ..
                } => {
                    let resolved = self
                        .resolved_type_tys
                        .get(&(ty.span.lo, ty.span.hi))
                        .copied()
                        .unwrap_or_else(|| self.type_ref_ty_silent(scope, ty));
                    if let TyKind::Obj(internal, _) = resolved.kind() {
                        covered.insert(internal);
                    }
                }
                Expr::Name(_) | Expr::Member { .. } => {
                    let object = match self.expr_lowers.get(&condition) {
                        Some(ExprLowering::SingletonValue(singleton)) => Some(singleton.classifier),
                        _ => self.expr_types.get(condition.0 as usize).and_then(|ty| {
                            let internal = ty.non_null().obj_internal()?;
                            self.resolved_type_name(internal)
                                .is_some_and(|shape| shape.is_object())
                                .then_some(internal)
                        }),
                    };
                    if let Some(object) = object.filter(|internal| descendants.contains(internal)) {
                        covered.insert(object);
                    }
                }
                Expr::NullLit => covers_null = true,
                _ => {}
            }
        }

        // A sealed subclass that is ITSELF sealed is covered when all of ITS subclasses are: the
        // hierarchy is a tree, and only its LEAVES can be instantiated. `sealed class Node { sealed
        // class Leaf : Node(); … }` covered by `IntLeaf`/`StrLeaf`/`Branch` is exhaustive, and
        // demanding `is Leaf` asked for a branch kotlinc rejects as redundant. The depth cap only
        // guards against a malformed hierarchy looping.
        fn uncovered_leaves(
            checker: &Checker<'_>,
            subclass: TypeName,
            covered: &crate::fx_hash::HashSet<TypeName>,
            covered_entries: &crate::fx_hash::HashSet<(TypeName, String)>,
            depth: u32,
            out: &mut Vec<TypeName>,
        ) {
            if covered.contains(&subclass) {
                return;
            }
            if checker.resolved_type_name(subclass).is_some_and(|shape| {
                !shape.enum_entries.is_empty()
                    && shape
                        .enum_entries
                        .iter()
                        .all(|entry| covered_entries.contains(&(subclass, entry.clone())))
            }) {
                return;
            }
            let nested: Vec<TypeName> = (depth < 16)
                .then(|| checker.resolved_type_name(subclass))
                .flatten()
                .map(|shape| shape.sealed_subclasses.iter_ids().collect())
                .unwrap_or_default();
            if nested.is_empty() {
                out.push(subclass);
                return;
            }
            for child in nested {
                uncovered_leaves(checker, child, covered, covered_entries, depth + 1, out);
            }
        }
        let mut uncovered = Vec::new();
        for subclass in subclasses {
            uncovered_leaves(
                self,
                subclass,
                &covered,
                &covered_entries,
                0,
                &mut uncovered,
            );
        }
        uncovered.sort_by(|left, right| left.path_cmp(*right));
        uncovered.dedup();
        let mut missing = uncovered
            .into_iter()
            .map(|subclass| {
                let name = subclass.nested_segment_ref();
                if self
                    .resolved_type_name(subclass)
                    .is_some_and(|shape| shape.is_object())
                {
                    name.to_string()
                } else {
                    format!("is {name}")
                }
            })
            .collect::<Vec<_>>();
        if subject.is_nullable() && !covers_null {
            missing.push("null".to_string());
        }
        Some(missing)
    }

    fn when_enum_missing_branches(
        &self,
        scope: &CheckerScope<'_>,
        subject_expression: Option<ExprId>,
        subject_ty: Option<Ty>,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        let subject = subject_ty?;
        let internal = subject.non_null().obj_internal()?;
        let entries = self.resolved_type_name(internal)?.enum_entries.clone();
        if entries.is_empty() {
            return None;
        }

        let mut covered = crate::fx_hash::HashSet::default();
        let mut covers_null = false;
        if let Some(path) = subject_expression.and_then(|subject| self.expr_access_path(subject)) {
            for exclusion in self.lookup_flow_exclusions(scope, &path) {
                match exclusion {
                    FlowExclusion::EnumEntry { classifier, name } if classifier == internal => {
                        covered.insert(name);
                    }
                    FlowExclusion::Null => covers_null = true,
                    FlowExclusion::Boolean(_)
                    | FlowExclusion::EnumEntry { .. }
                    | FlowExclusion::Singleton(_)
                    | FlowExclusion::Classifier(_) => {}
                }
            }
        }
        for condition in arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .flat_map(|arm| &arm.conditions)
        {
            let condition = condition.expression();
            if let Some(entry) = self
                .resolved_enum_entries
                .get(&condition)
                .filter(|entry| entry.classifier == internal)
            {
                covered.insert(entry.name.clone());
            } else if matches!(self.file.expr(condition), Expr::NullLit) {
                covers_null = true;
            }
        }

        let mut missing = entries
            .into_iter()
            .filter(|entry| !covered.contains(entry))
            .collect::<Vec<_>>();
        if subject.is_nullable() && !covers_null {
            missing.push("null".to_string());
        }
        Some(missing)
    }

    fn when_boolean_missing_branches(
        &self,
        scope: &CheckerScope<'_>,
        subject_expression: Option<ExprId>,
        subject_ty: Option<Ty>,
        arms: &[WhenArm],
    ) -> Option<Vec<String>> {
        let subject = subject_ty?;
        if subject.non_null() != Ty::Boolean {
            return None;
        }
        let mut covered = crate::fx_hash::HashSet::default();
        let mut covers_null = false;
        if let Some(path) = subject_expression.and_then(|subject| self.expr_access_path(subject)) {
            for exclusion in self.lookup_flow_exclusions(scope, &path) {
                match exclusion {
                    FlowExclusion::Boolean(value) => {
                        covered.insert(value);
                    }
                    FlowExclusion::Null => covers_null = true,
                    FlowExclusion::EnumEntry { .. }
                    | FlowExclusion::Singleton(_)
                    | FlowExclusion::Classifier(_) => {}
                }
            }
        }
        for condition in arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .flat_map(|arm| &arm.conditions)
        {
            match self.file.expr(condition.expression()) {
                Expr::BoolLit(value) => {
                    covered.insert(*value);
                }
                Expr::NullLit => covers_null = true,
                _ => {}
            }
        }
        let mut missing = [false, true]
            .into_iter()
            .filter(|value| !covered.contains(value))
            .map(|value| value.to_string())
            .collect::<Vec<_>>();
        if subject.is_nullable() && !covers_null {
            missing.push("null".to_string());
        }
        Some(missing)
    }
}

impl super::TypeInfo {
    /// Whether the checker proved the `when` at `expression` exhaustive, by an `else` branch or by
    /// covering every value of its subject.
    pub fn when_is_exhaustive(&self, expression: ExprId) -> bool {
        self.exhaustive_whens.contains(&expression)
    }

    /// The selected failure helper for an eligible `when`. Older libraries lack the helper and
    /// use the ordinary `NoWhenBranchMatchedException` construction.
    pub fn when_subject_failure(&self, expression: ExprId) -> Option<&RuntimeFunction> {
        let whens = &self.exhaustive_whens;
        whens
            .failing_with_subject
            .contains(&expression)
            .then_some(whens.subject_failure.as_ref())
            .flatten()
    }
}
