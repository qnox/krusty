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

#[derive(Clone, Copy)]
struct EqualityOperandClass {
    enum_class: bool,
    value_class: bool,
    structural: bool,
    builtin: bool,
    final_class: bool,
}

impl Checker<'_> {
    /// Decide structural equality once, using the checked operand types for diagnostic text and
    /// the pre-flow and refined views to distinguish errors from smart-cast warnings.
    pub(in crate::resolve) fn check_equality_operands(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        operator: crate::ast::BinOp,
        actual: [Ty; 2],
        original: [Ty; 2],
        narrowed: [Ty; 2],
    ) -> Ty {
        use crate::resolve::equality_bounds::equality_types_compatible;
        use crate::resolve::{binary_result_with, BinaryRefusal};

        let [left, right] = actual.map(|ty| self.builtin_operator_operand(scope, ty));
        let result = binary_result_with(
            &|_| false,
            &|left, right| equality_types_compatible(self, left, right),
            operator,
            left,
            right,
        );
        let ty = match result {
            Ok(ty) => ty,
            Err(BinaryRefusal::Mismatch) if left.mentions_pending() || right.mentions_pending() => {
                return Ty::Pending;
            }
            Err(BinaryRefusal::Mismatch) => Ty::Error,
            Err(_) => return Ty::Error,
        };
        let structural_diagnostic = names::INCOMPATIBLE_STRUCTURAL_CLASS_COMPARISON;
        let structural_rule = self.file.language.strict_equality_for_structural_classes
            && structural_diagnostic
                .severity(self.file.language.reference.release())
                .is_some();
        let source = self.fed_source();
        let context = TyCtx::new();
        let classify = |ty: Ty| {
            let classifier = ty
                .kotlin_class_internal()
                .and_then(|name| source.classifier(name));
            let enum_class = classifier.as_ref().is_some_and(|class| class.is_enum());
            let value_class = classifier
                .as_ref()
                .is_some_and(|class| class.value_underlying.is_some());
            let structural = classifier.as_ref().is_some_and(|class| {
                class.is_annotation() || class.is_final() && (class.is_data || class.is_full_value)
            });
            let semantic = ty.canonical_semantic();
            let builtin = semantic.is_numeric_or_char()
                || matches!(semantic, Ty::Boolean | Ty::String | Ty::Unit);
            let final_class = builtin || classifier.is_some_and(|class| class.is_final());
            EqualityOperandClass {
                enum_class,
                value_class,
                structural,
                builtin,
                final_class,
            }
        };
        let incompatible = |pair: [Ty; 2], after_smartcast: bool| {
            if pair.iter().any(|ty| {
                ty.mentions_error()
                    || ty.mentions_pending()
                    || matches!(*ty, Ty::Nothing | Ty::Null)
            }) {
                return None;
            }
            let [left, right] =
                pair.map(|ty| self.equality_comparison_head(scope, ty, &mut HashSet::default()));
            let classes = [left, right].map(classify);
            let [lhs, rhs] = classes;
            let enum_comparison = lhs.enum_class || rhs.enum_class;
            let builtin_comparison = lhs.value_class || rhs.value_class || enum_comparison;
            let structural_comparison = structural_rule
                && (lhs.structural || rhs.structural)
                && !(lhs.builtin || rhs.builtin);
            if !(builtin_comparison || structural_comparison)
                || is_subtype(&context, self, left, right)
                || is_subtype(&context, self, right, left)
            {
                return None;
            }
            if builtin_comparison {
                if enum_comparison
                    && classes
                        .iter()
                        .all(|class| class.enum_class || (!class.final_class && !class.value_class))
                {
                    return Some(
                        if after_smartcast || pair.iter().all(|ty| ty.upper_bound_admits_null()) {
                            names::INCOMPATIBLE_ENUM_COMPARISON
                        } else {
                            names::INCOMPATIBLE_ENUM_COMPARISON_ERROR
                        },
                    );
                }
                return Some(if after_smartcast {
                    names::EQUALITY_NOT_APPLICABLE_WARNING
                } else {
                    names::EQUALITY_NOT_APPLICABLE
                });
            }
            Some(structural_diagnostic)
        };
        let diagnostic = incompatible(original, false)
            .or_else(|| {
                (original != narrowed)
                    .then(|| incompatible(narrowed, true))
                    .flatten()
            })
            .or_else(|| (ty == Ty::Error).then_some(names::EQUALITY_NOT_APPLICABLE));
        let Some(diagnostic) = diagnostic else {
            self.check_equality_bound_comparison(scope, expression, original, narrowed);
            return ty;
        };
        let is_error = matches!(
            diagnostic,
            names::INCOMPATIBLE_ENUM_COMPARISON_ERROR | names::EQUALITY_NOT_APPLICABLE
        );
        let suppressed = self.suppresses_diagnostic(diagnostic.as_str());
        if !suppressed {
            let [left, right] = actual.map(|ty| self.diagnostic_type_name(ty, &actual));
            let op = if operator == crate::ast::BinOp::Ne {
                "!="
            } else {
                "=="
            };
            let message = match diagnostic {
                names::INCOMPATIBLE_ENUM_COMPARISON | names::INCOMPATIBLE_ENUM_COMPARISON_ERROR => {
                    format!(
                        "Comparison of incompatible enums '{left}' and '{right}' is always unsuccessful."
                    )
                }
                names::EQUALITY_NOT_APPLICABLE => {
                    format!("Operator '{op}' cannot be applied to '{left}' and '{right}'.")
                }
                names::EQUALITY_NOT_APPLICABLE_WARNING => {
                    format!(
                        "Comparison with '{op}' might not be intended because '{left}' and '{right}' are incompatible types."
                    )
                }
                _ => format!(
                    "Comparison is always unsuccessful because '{left}' and '{right}' are incompatible types with structural equality."
                ),
            };
            let span = self.equality_expression_span(expression);
            if diagnostic == names::EQUALITY_NOT_APPLICABLE {
                self.diags.error_named_kind(
                    span,
                    crate::diag::DiagnosticKind::IncompatibleEquality,
                    diagnostic,
                    message,
                );
            } else if is_error {
                self.diags.error_named(span, diagnostic, message);
            } else {
                self.diags.warning_named(span, diagnostic, message);
            }
        }
        if is_error && !suppressed {
            ty
        } else {
            Ty::Boolean
        }
    }

    fn equality_expression_span(&self, expression: ExprId) -> Span {
        let span = self.span(expression);
        let crate::ast::Expr::Binary { lhs, rhs, .. } = self.file.expr(expression) else {
            return span;
        };
        let parentheses = &self.file.parenthesized_expression_spans;
        Span::new(
            parentheses
                .get(&lhs.0)
                .map_or(span.lo, |operand| operand.lo),
            parentheses
                .get(&rhs.0)
                .map_or(span.hi, |operand| operand.hi),
        )
    }

    fn check_equality_bound_comparison(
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
        let span = self.equality_expression_span(expression);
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
        let any = crate::types::wk::any();
        selected
            .member
            .overridden_declarations
            .iter()
            .any(|declaration| {
                declaration.owner == any
                    && declaration.name.as_ref() == "equals"
                    && declaration.receiver.is_none()
                    && declaration.params.as_ref() == [Ty::nullable(Ty::obj_name(any))]
                    && declaration.ret == Ty::Boolean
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
        let receiver_ty = self
            .checked_read_intersections
            .get(&receiver)
            .copied()
            .unwrap_or(checked_ty);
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

    pub(in crate::resolve) fn equality_comparison_head(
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
