//! Context and publication of values checked against an expected expression type.

use super::{signed_literal_ty, unsigned_literal_ty, Checker, CheckerScope, IntegerConstant};
use crate::ast::{Expr, ExprId};
use crate::fir::{DeclarationId, ResolvedModuleIndex};
use crate::types::{Ty, TyKind};

/// Inference evidence may be more precise than a declaration's denotable public result. Rechecking
/// its body consumes the former; call sites and declaration ABI continue to consume the latter.
pub(super) fn declaration_body_type(
    index: Option<&ResolvedModuleIndex>,
    declaration: Option<DeclarationId>,
    published: Ty,
) -> Ty {
    declaration
        .and_then(|declaration| index?.signature(declaration))
        .and_then(|signature| signature.inferred_body_result())
        .map_or(published, |result| result.get())
}

impl Checker<'_> {
    /// The type an integer literal, or an expression folded to an integer constant, takes where
    /// `expected` is wanted; `None` for any other expression.
    pub(super) fn integer_constant_type_for_expected(
        &self,
        expression: ExprId,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        Some(if let Expr::IntLit(value) = self.file.expr(expression) {
            self.contextual_signed_integer_literal_type(*value, expected)
        } else if let Expr::UIntLit(value) = self.file.expr(expression) {
            self.contextual_unsigned_integer_literal_type(*value, expected)
        } else {
            match self.integer_constant_provenance(expression)? {
                IntegerConstant::Signed(value) => {
                    let narrows = expected.is_some_and(|expected| {
                        matches!(
                            self.integer_literal_semantic_type(expected.non_null()),
                            Ty::Byte | Ty::Short
                        )
                    });
                    let expected = expected.filter(|_| {
                        !narrows
                            || super::integer_constants::denotes_integer_literal(
                                self.file, expression,
                            )
                    });
                    self.contextual_signed_integer_literal_type(i64::from(value), expected)
                }
                IntegerConstant::Unsigned(value) => {
                    let Some(value) = i64::try_from(value).ok() else {
                        return Some(Ty::ULong);
                    };
                    self.contextual_unsigned_integer_literal_type(value, expected)
                }
                IntegerConstant::DivisionByZero | IntegerConstant::ExplicitCall => self
                    .contextual_integer_literal_type(
                        expected,
                        IntegerConstant::division_by_zero_type,
                    ),
            }
        })
    }

    /// The expression type used by assignability and overload checks. Callable references keep a
    /// nominal reflection type (`KFunction`/`KProperty`) and an exact callable signature; only a
    /// functional expectation consumes the latter. Every checking seam uses this one policy.
    pub(super) fn expression_type_for_expected(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Ty {
        self.expression_type_for_expected_with_numeric_class(
            scope, expression, nominal, expected, true,
        )
    }

    fn expression_type_for_expected_with_numeric_class(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
        allow_numeric_class: bool,
    ) -> Ty {
        let expected = self.declared_function_semantic_type(expected);
        if allow_numeric_class && self.numeric_class_conversion(expression, nominal, expected) {
            // The conversion is the expression's value at this boundary; it is committed by
            // `recorded_expression_type_for_expected`, never by this read-only probe.
            expected
        } else if let Some(literal) =
            self.integer_constant_type_for_expected(expression, Some(expected))
        {
            literal
        } else if expected.non_null().is_fun() {
            self.expression_function_types(scope, expression, nominal)
                .into_iter()
                .find(|function| self.receiver_is_assignable(*function, expected))
                .unwrap_or(nominal)
        } else if !self.receiver_is_assignable(nominal, expected) {
            if let Some(reflect) =
                self.reflective_reference_for_expected(expression, nominal, expected)
            {
                reflect
            } else if self.conditional_branches_admit_expected(expression, expected) {
                expected
            } else {
                self.flow_read_path(expression)
                    .map(|path| self.lookup_intersection_narrowing(scope, &path))
                    .into_iter()
                    .flatten()
                    .find(|&constituent| self.receiver_is_assignable(constituent, expected))
                    .unwrap_or(nominal)
            }
        } else {
            self.intersection_constituent_for_expected(nominal, expected)
                .unwrap_or(nominal)
        }
    }

    pub(super) fn recorded_expression_type_for_expected(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Ty {
        self.recorded_expression_type_for_expected_with_numeric_class(
            scope, expression, nominal, expected, true,
        )
    }

    /// Individual conditional branches do not undergo `@kotlin.NumericClass` conversions; the
    /// conditional expression as a whole converts at its enclosing boundary instead.
    pub(super) fn recorded_branch_type_for_expected(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Ty {
        // A branch that is a reflective object the expectation already accepts stays one, unless
        // a declaration fixes the conditional to that function type.
        if self.reflective_callable_references.contains(&expression)
            && !self
                .conditional_flow
                .expectation_frames
                .last()
                .is_some_and(|frame| frame.is_declared())
            && self.receiver_is_assignable(nominal, expected)
        {
            return nominal;
        }
        self.recorded_expression_type_for_expected_with_numeric_class(
            scope, expression, nominal, expected, false,
        )
    }

    fn recorded_expression_type_for_expected_with_numeric_class(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
        allow_numeric_class: bool,
    ) -> Ty {
        let contextual = self.expression_type_for_expected_with_numeric_class(
            scope,
            expression,
            nominal,
            expected,
            allow_numeric_class,
        );
        let selected_intersection_projection = contextual != nominal
            && (self
                .flow_read_path(expression)
                .map(|path| self.lookup_intersection_narrowing(scope, &path))
                .is_some_and(|constituents| constituents.contains(&contextual))
                || self
                    .intersection_constituent_for_expected(nominal, contextual)
                    .is_some());
        if selected_intersection_projection {
            // This is a committed value boundary, not candidate probing. Publish the exact
            // constituent selected from the proven non-denotable intersection so checked FIR can
            // carry the cast and every later phase remains purely structural.
            self.selected_value_smartcasts
                .insert(expression, contextual);
        }
        if allow_numeric_class
            && contextual == expected
            && self.numeric_class_conversion(expression, nominal, expected)
        {
            self.selected_numeric_class_conversions
                .insert(expression, expected);
            self.selected_numeric_conversions.remove(&expression);
        } else {
            self.selected_numeric_class_conversions.remove(&expression);
            if contextual != nominal
                && !matches!(
                    self.file.expr(expression),
                    Expr::IntLit(_) | Expr::UIntLit(_)
                )
                && self.integer_constant_provenance(expression).is_some()
            {
                // A conditional of constants takes its type from its leaves: each constant is
                // adapted where it is written, not converted after the conditional runs. A
                // reference expectation (`Number`, `Int?`) boxes the conditional's value instead.
                if !(expected.is_numeric()
                    && self.adapt_constant_conditional_leaves(scope, expression, contextual))
                {
                    self.selected_numeric_conversions
                        .insert(expression, expected);
                }
            }
        }
        contextual
    }

    /// A conditional of integer constants adapts each constant where it is written, as kotlinc
    /// types the leaves, instead of converting the conditional's `Int` value afterwards. Returns
    /// whether `expression` is such a conditional.
    pub(super) fn adapt_constant_conditional_leaves(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expected: Ty,
    ) -> bool {
        let Some(branches) =
            super::integer_constants::integer_constant_branches(self.file, expression)
        else {
            return false;
        };
        for branch in branches {
            let leaf = self.expr_types[branch.0 as usize];
            let adapted = self.recorded_expression_type_for_expected_with_numeric_class(
                scope, branch, leaf, expected, false,
            );
            // An arithmetic leaf keeps its operand width: its conversion is recorded, and its
            // own type stays the one the arithmetic wraps in.
            if self.selected_numeric_conversions.get(&branch) != Some(&adapted) {
                self.set(branch, adapted);
            }
        }
        self.set(expression, expected);
        true
    }

    /// Contextual scalar expected by an integer literal, following symbolic bounds until the first
    /// semantic value type. A lexically fixed `T : Int` remains the expression's checked type when
    /// the literal fits: every legal instantiation of a type variable bounded by a final scalar is
    /// that scalar, while publishing the symbolic `T` preserves the selected generic value boundary
    /// in checked FIR. Non-scalar bounds (`T : Number`) deliberately fall back to the ordinary
    /// no-context literal type.
    fn contextual_integer_literal_type(
        &self,
        expected: Option<Ty>,
        literal_type: impl FnOnce(Option<Ty>) -> Ty,
    ) -> Ty {
        let Some(expected) = expected else {
            return literal_type(None);
        };
        let symbolic = expected.non_null();
        let mut bound = symbolic;
        while let TyKind::TyParam(_, upper) | TyKind::Var(_, upper) = bound.kind() {
            bound = upper.non_null();
        }
        let scalar = self.integer_literal_semantic_type(bound);
        let concrete = literal_type(Some(scalar));
        // An expected type that is only a lower bound of what the expression produces, as an
        // elvis's left value is of its fallback, gives the literal its type's scalar, never the
        // type parameter itself: the constant is not a value of `T`.
        if symbolic.is_ty_param()
            && !self.checking_under_lower_bound()
            && scalar.scalar_value_repr().is_some()
            && concrete == scalar
        {
            symbolic
        } else {
            concrete
        }
    }

    pub(super) fn contextual_signed_integer_literal_type(
        &self,
        value: i64,
        expected: Option<Ty>,
    ) -> Ty {
        self.contextual_integer_literal_type(expected, |expected| {
            signed_literal_ty(value, expected)
        })
    }

    pub(super) fn contextual_unsigned_integer_literal_type(
        &self,
        value: i64,
        expected: Option<Ty>,
    ) -> Ty {
        self.contextual_integer_literal_type(expected, |expected| {
            unsigned_literal_ty(value, expected)
        })
    }
}
