//! Diagnostics for equality operands with a declared equality bound.

use super::{Checker, CheckerScope, ExprId, Span, Ty};
use crate::assignable::{is_subtype, TyCtx};
use crate::diag::DiagnosticName;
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
    pub(in crate::resolve) fn check_equality_bound_comparison(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        original: [Ty; 2],
        narrowed: [Ty; 2],
    ) {
        let incompatible = DiagnosticName::parse("EQUALITY_NOT_APPLICABLE_BY_EQUALITY_BOUNDS")
            .expect("cataloged equality diagnostic");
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
            BoundComparison::Suspicious { left: left_bound, right: right_bound } => {
                let types = [left, right, left_bound, right_bound];
                (
                    DiagnosticName::parse("EQUALITY_SUSPICIOUS_BY_EQUALITY_BOUNDS")
                        .expect("cataloged equality diagnostic"),
                    format!(
                        "Comparison might not be intended:\n - Type of left-hand side '{}' is not a subtype of equality bound of right-hand side '{}'.\n - Type of right-hand side '{}' is not a subtype of equality bound of left-hand side '{}'.\n\nIf the comparison is intended, suppress this warning or add an explicit 'is' check before the comparison.",
                        display(left, &types), display(right_bound, &types),
                        display(right, &types), display(left_bound, &types),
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
        if std::env::var_os("KRUSTY_TRACE_EQUALITY_BOUNDS").is_some() {
            eprintln!("equality operands {operands:?}, type heads {left_type:?} {right_type:?}, declared bounds {left_bound:?} {right_bound:?}");
        }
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
