//! Diagnostics for equality operands with a declared equality bound.

use super::super::{NarrowPath, ResolvedCall};
use super::{Checker, CheckerScope, ExprId, Span, Ty};
use crate::assignable::{is_subtype, TyCtx};
use crate::ast::Expr;
use crate::diag::names;
use crate::fx_hash::HashSet;
use crate::symbol_source::SymbolSource;
use crate::types::{TyKind, TyParamName};

#[derive(Clone, Copy)]
enum BoundComparison {
    Left(Ty),
    Right(Ty),
    Suspicious { left: Ty, right: Ty },
}

impl Checker<'_> {
    /// The structural-equality feature is independent from user-declared equality bounds.
    pub(in crate::resolve) fn check_structural_equality_comparison(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        original: [Ty; 2],
        narrowed: [Ty; 2],
    ) -> bool {
        let diagnostic = names::INCOMPATIBLE_STRUCTURAL_CLASS_COMPARISON;
        if !self.file.language.strict_equality_for_structural_classes
            || diagnostic
                .severity(self.file.language.reference.release())
                .is_none()
        {
            return false;
        }
        let source = self.fed_source();
        let context = TyCtx::new();
        let classify = |ty: Ty| {
            let classifier = ty
                .kotlin_class_internal()
                .and_then(|name| source.classifier(name));
            let structural = classifier.as_ref().is_some_and(|class| {
                class.is_annotation() || class.is_final() && (class.is_data || class.is_full_value)
            });
            let semantic = ty.canonical_semantic();
            let has_builtin_check = semantic.is_numeric_or_char()
                || matches!(semantic, Ty::Boolean | Ty::String | Ty::Unit)
                || classifier
                    .is_some_and(|class| class.is_enum() || class.value_underlying.is_some());
            (structural, has_builtin_check)
        };
        let incompatible = |pair: [Ty; 2]| {
            if pair.iter().any(|ty| {
                ty.mentions_error()
                    || ty.mentions_pending()
                    || matches!(*ty, Ty::Nothing | Ty::Null)
            }) {
                return false;
            }
            let [left, right] =
                pair.map(|ty| self.equality_comparison_head(scope, ty, &mut HashSet::default()));
            let [(left_structural, left_builtin), (right_structural, right_builtin)] =
                [left, right].map(classify);
            (left_structural || right_structural)
                && !(left_builtin || right_builtin)
                && !is_subtype(&context, self, left, right)
                && !is_subtype(&context, self, right, left)
        };
        let operands = if incompatible(original) {
            original
        } else if original != narrowed && incompatible(narrowed) {
            narrowed
        } else {
            return false;
        };
        if !self.suppresses_diagnostic(diagnostic.as_str()) {
            let [left, right] = operands.map(|ty| self.diagnostic_type_name(ty, &operands));
            self.diags.warning_named(
                self.span(expression),
                diagnostic,
                format!(
                    "Comparison is always unsuccessful because '{left}' and '{right}' are incompatible types with structural equality."
                ),
            );
        }
        true
    }

    pub(in crate::resolve) fn check_equality_bound_comparison(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        original: [Ty; 2],
        narrowed: [Ty; 2],
    ) {
        let incompatible = names::EQUALITY_NOT_APPLICABLE_BY_EQUALITY_BOUNDS;
        if !self.file.language.strict_equality
            || incompatible
                .severity(self.file.language.reference.release())
                .is_none()
        {
            return;
        }
        let original_result = self.classify_bound_comparison(scope, original);
        let result = if original == narrowed {
            original_result
        } else {
            match original_result {
                Some(BoundComparison::Left(_) | BoundComparison::Right(_)) => original_result,
                _ => self.classify_bound_comparison(scope, narrowed),
            }
        };
        let Some(result) = result else { return };
        let span: Span = self.span(expression);
        let [left, right] = narrowed;
        let display = |ty, related: &[Ty]| self.diagnostic_type_name(ty, related);
        let (name, message) = match result {
            BoundComparison::Left(bound) => (
                incompatible,
                format!(
                    "Equality operator is not applicable: equality bound type of left-hand side '{}' and type of right-hand side '{}' are incompatible.",
                    display(bound, &[bound, right]),
                    display(right, &[bound, right]),
                ),
            ),
            BoundComparison::Right(bound) => (
                incompatible,
                format!(
                    "Equality operator is not applicable: type of left-hand side '{}' and equality bound type of right-hand side '{}' are incompatible.",
                    display(left, &[left, bound]),
                    display(bound, &[left, bound]),
                ),
            ),
            BoundComparison::Suspicious {
                left: left_bound,
                right: right_bound,
            } => {
                let types = [left, right, left_bound, right_bound];
                (
                    names::EQUALITY_SUSPICIOUS_BY_EQUALITY_BOUNDS,
                    format!(
                        "Comparison might not be intended:\n - Type of left-hand side '{}' is not a subtype of equality bound of right-hand side '{}'.\n - Type of right-hand side '{}' is not a subtype of equality bound of left-hand side '{}'.\n\nIf the comparison is intended, suppress this warning or add an explicit 'is' check before the comparison.",
                        display(left, &types),
                        display(right_bound, &types),
                        display(right, &types),
                        display(left_bound, &types),
                    ),
                )
            }
        };
        if !self.suppresses_diagnostic(name.as_str()) {
            self.diags.warning_named(span, name, message);
        }
    }

    fn classify_bound_comparison(
        &self,
        scope: &CheckerScope<'_>,
        operands: [Ty; 2],
    ) -> Option<BoundComparison> {
        let [left, right] = operands;
        if operands.iter().any(|ty| {
            ty.mentions_error() || ty.mentions_pending() || matches!(*ty, Ty::Nothing | Ty::Null)
        }) {
            return None;
        }
        let [left_type, right_type] =
            operands.map(|ty| self.equality_comparison_head(scope, ty, &mut HashSet::default()));
        let left_bound = self.comparison_bound(left, left_type);
        let right_bound = self.comparison_bound(right, right_type);
        let bounds = [left_bound, right_bound];
        if bounds == [None; 2] {
            return None;
        }
        let context = TyCtx::new();
        let subtype = |sub: Ty, sup: Ty| is_subtype(&context, self, sub.non_null(), sup.non_null());
        let unrelated = |l, r| !subtype(l, r) && !subtype(r, l);
        let source = self.fed_source();
        let classifier = |ty: Ty| {
            ty.kotlin_class_internal()
                .and_then(|name| source.classifier(name))
        };
        let final_class = |ty: Ty| match ty.kind() {
            TyKind::Intersection(parts) => parts
                .iter()
                .copied()
                .any(|part| classifier(part).is_some_and(|class| class.is_final())),
            _ => classifier(ty).is_some_and(|class| class.is_final()),
        };
        let concrete_class = |ty| classifier(ty).is_some_and(|class| !class.is_interface());
        let incompatible = |l, r| {
            (final_class(l) || final_class(r) || (concrete_class(l) && concrete_class(r)))
                && unrelated(l, r)
        };
        if let Some(bound) = left_bound.filter(|bound| incompatible(bound.non_null(), right_type)) {
            return Some(BoundComparison::Left(bound));
        }
        if let Some(bound) = right_bound.filter(|bound| incompatible(left_type, bound.non_null())) {
            return Some(BoundComparison::Right(bound));
        }
        let [Some(left_bound), Some(right_bound)] = bounds else {
            return None;
        };
        (!subtype(left_type, right_bound) && !subtype(right_type, left_bound)).then_some(
            BoundComparison::Suspicious {
                left: left_bound,
                right: right_bound,
            },
        )
    }

    /// A successful checked equality call proves the bound, including in an executed safe
    /// selector. The condition collector calls this only when the expression returned true.
    pub(in crate::resolve) fn direct_equality_bound_narrowing(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<(NarrowPath, Ty)> {
        if !self.is_checked_equality_call(expression) {
            return None;
        }
        let (receiver, args) = match self.file.expr(expression) {
            Expr::Call { callee, args } => {
                let Expr::Member { receiver, .. } = self.file.expr(*callee) else {
                    return None;
                };
                (*receiver, args)
            }
            Expr::SafeCall {
                receiver,
                args: Some(args),
                ..
            } => (*receiver, args),
            _ => return None,
        };
        let [operand] = args.as_slice() else {
            return None;
        };
        self.equality_bound_narrowing(scope, receiver, *operand, true)
    }

    /// Only the checked override relation of the selected declaration can prove this bound.
    fn is_checked_equality_call(&self, expression: ExprId) -> bool {
        let Some(ResolvedCall::Member(selected)) = self.resolved_calls.get(&expression) else {
            return false;
        };
        let member = &selected.member;
        if let Some(declaration) = member.stable_declaration {
            return self.selected_any_equals_override(declaration).is_some();
        }
        let any = crate::types::wk::any();
        member.external_identity.is_some()
            && member.overridden_declarations.iter().any(|overridden| {
                overridden.owner == any
                    && overridden.name.as_ref() == "equals"
                    && overridden.receiver.is_none()
                    && overridden.params.as_ref() == [Ty::nullable(Ty::obj_name(any))]
                    && overridden.ret == Ty::Boolean
            })
    }

    pub(in crate::resolve) fn equality_bound_narrowing(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        operand: ExprId,
        direct_call: bool,
    ) -> Option<(NarrowPath, Ty)> {
        let checked_ty = *self.expr_types.get(receiver.0 as usize)?;
        let receiver_ty = if direct_call {
            self.checked_read_intersections
                .get(&receiver)
                .copied()
                .or_else(|| self.receiver_intersection_view(scope, receiver))
                .unwrap_or(checked_ty)
        } else {
            checked_ty
        };
        let bound = self.equality_bound_for_flow(scope, receiver_ty)?;
        let path = self.expr_access_path(operand)?;
        let declared = self.stable_path_ty(scope, &path, self.span(operand))?;
        let bound = if !direct_call && declared.upper_bound_admits_null() {
            bound
        } else {
            bound.non_null()
        };
        self.receiver_is_assignable(bound, declared)
            .then_some((path, bound))
    }

    /// The bound proved by equality also applies when the receiver's type has several conjuncts.
    /// A nullable receiver can compare equal to null without dispatching to `equals`.
    pub(in crate::resolve) fn equality_bound_for_flow(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
    ) -> Option<Ty> {
        if !self.file.language.strict_equality {
            return None;
        }
        let head = self.equality_comparison_head(scope, receiver, &mut HashSet::default());
        let bound = self.comparison_bound(receiver, head)?;
        Some(if receiver.upper_bound_admits_null() {
            Ty::nullable(bound)
        } else {
            bound
        })
    }

    fn comparison_bound(&self, receiver: Ty, head: Ty) -> Option<Ty> {
        let bound = match head.kind() {
            TyKind::Intersection(parts) => {
                let bounds = parts
                    .iter()
                    .copied()
                    .filter_map(|ty| {
                        self.equality_bound_for_receiver(ty)
                            .map(|bound| self.equality_bound_type(bound))
                    })
                    .collect::<Vec<_>>();
                if bounds.is_empty() {
                    return None;
                }
                Ty::intersection(&bounds)
            }
            _ => self.equality_bound_type(self.equality_bound_for_receiver(head)?),
        };
        Some(if receiver.is_nullable() {
            Ty::nullable(bound)
        } else {
            bound
        })
    }

    fn equality_comparison_head(
        &self,
        scope: &CheckerScope<'_>,
        ty: Ty,
        active: &mut HashSet<TyParamName>,
    ) -> Ty {
        let ty = ty.non_null();
        match ty.kind() {
            TyKind::Obj(name, _) => self.equality_bound_type(Ty::obj_name(name)),
            TyKind::TyParam(identity, bound) | TyKind::Var(identity, bound) => {
                if !active.insert(identity) {
                    return Ty::obj("kotlin/Any");
                }
                let bounds = std::iter::once(bound)
                    .chain(self.semantic_tparam_extra_bounds(scope, ty))
                    .map(|bound| self.equality_comparison_head(scope, bound, active))
                    .collect::<Vec<_>>();
                active.remove(&identity);
                Ty::intersection(&bounds)
            }
            TyKind::Intersection(parts) => {
                let bounds = parts
                    .iter()
                    .copied()
                    .map(|part| self.equality_comparison_head(scope, part, active))
                    .collect::<Vec<_>>();
                Ty::intersection(&bounds)
            }
            TyKind::DefinitelyNotNull(inner) => self.equality_comparison_head(scope, inner, active),
            _ => ty,
        }
    }
}
