//! `when` exhaustiveness: the branches a `when` without an `else` still misses over a sealed,
//! enum, or `Boolean` subject, and the diagnostic naming them.

use super::for_loop_iteration::RuntimeFunction;
use super::scope::FlowExclusion;
use super::{Checker, CheckerScope, ExprLowering};
use crate::ast::{Expr, ExprId, WhenArm};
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
        when: ExprId,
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
            let start = self.span(when).lo;
            let subject = self.diagnostic_type_name(subject, &[subject]);
            self.diags.warning_named(
                Span::new(start, start.saturating_add(4)),
                names::WHEN_SUBJECT_CAN_BE_NULL_IN_JAVA,
                format!("'when' subject of type '{subject}' can be null in Java, but null is not handled in any branch. Consider adding a 'null' branch."),
            );
        }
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
        self.when_type_check_missing_branches(subject_ty, arms)
            .or_else(|| {
                self.when_sealed_missing_branches(scope, subject_expression, subject_ty, arms)
            })
            .or_else(|| {
                self.when_enum_missing_branches(scope, subject_expression, subject_ty, arms)
            })
            .or_else(|| {
                self.when_boolean_missing_branches(scope, subject_expression, subject_ty, arms)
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

    pub(super) fn non_exhaustive_when_message(missing: Option<Vec<String>>) -> String {
        let Some(missing) = missing.filter(|branches| !branches.is_empty()) else {
            return "'when' expression must be exhaustive. Add an 'else' branch.".to_string();
        };
        let branches = missing
            .iter()
            .map(|branch| format!("'{branch}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let noun = if missing.len() == 1 {
            "branch"
        } else {
            "branches"
        };
        format!(
            "'when' expression must be exhaustive. Add the {branches} {noun} or an 'else' branch."
        )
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
