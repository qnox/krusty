//! Checked FIR construction for source binary expressions: selected member calls, built-in
//! operations, operand types, and the conversions that bring each operand to its selected type.

use super::*;
use crate::types::TyKind;

/// Semantic operand type used to select Kotlin's built-in equality shape. A bare type parameter
/// contributes its declared upper bound, including that bound's nullability. This is deliberately
/// separate from range selection: flexible platform nullability remains part of equality.
fn equality_operand_type(ty: Ty) -> Ty {
    {
        let ty = ty.canonical_semantic();
        match ty.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => equality_operand_type(bound),
            _ => ty,
        }
    }
}

/// One operand of a built-in binary operation: its source expression, its checked type, and the
/// type the operation consumes it at when that differs from the checked type.
pub(super) struct BinaryOperand {
    pub(super) source: ExprId,
    pub(super) ty: ResolvedTy,
    pub(super) target: Option<ResolvedTy>,
}

impl BodyFirChecker<'_> {
    /// Build one already-resolved source binary expression.
    ///
    /// The resolver owns operator selection. This stage preserves its selected callable or
    /// primitive operation.
    pub(super) fn checked_binary_source_expression(
        &mut self,
        expression: ExprId,
        source_operation: BinOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let selected_name = match source_operation {
            BinOp::Add => Some("plus"),
            BinOp::Sub => Some("minus"),
            BinOp::Mul => Some("times"),
            BinOp::Div => Some("div"),
            BinOp::Rem => Some("rem"),
            BinOp::Eq | BinOp::Ne => Some("equals"),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Some("compareTo"),
            BinOp::And | BinOp::Or | BinOp::RefEq | BinOp::RefNe => None,
        };
        if let Some((operation, lhs_target, rhs_target, zero_divisor)) = selected_name
            .and_then(|name| self.selected_primitive_binary_operation(expression, name))
        {
            let span = self
                .file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let lhs = BinaryOperand {
                source: lhs,
                ty: self.expression_type(lhs)?,
                target: Some(self.resolved_type(span, lhs_target)?),
            };
            let rhs = BinaryOperand {
                source: rhs,
                ty: self.expression_type(rhs)?,
                target: Some(self.resolved_type(span, rhs_target)?),
            };
            return self.checked_binary_expression_at_targets(operation, lhs, rhs, zero_divisor);
        }
        if matches!(
            source_operation,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        ) && self.selected_ieee_relational_operation(expression)
        {
            // The operator is already selected and checked. Primitive floating relations use IEEE
            // ordering directly; an explicit `.compareTo()` remains a selected call returning Int.
            return self.builtin_binary_expression(expression, source_operation, lhs, rhs);
        }
        if let Some(convention) =
            selected_name.filter(|name| self.selected_operator(expression, name))
        {
            if matches!(
                source_operation,
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
            ) {
                let selected =
                    self.source_member_operator_call(expression, convention, lhs, &[rhs])?;
                let FirExprKind::Call(call) = selected else {
                    unreachable!("a selected member operator always produces a call")
                };
                let operation = match source_operation {
                    BinOp::Lt => FirBinaryOperation::Less,
                    BinOp::Le => FirBinaryOperation::LessOrEqual,
                    BinOp::Gt => FirBinaryOperation::Greater,
                    BinOp::Ge => FirBinaryOperation::GreaterOrEqual,
                    BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::Eq
                    | BinOp::Ne
                    | BinOp::And
                    | BinOp::Or
                    | BinOp::RefEq
                    | BinOp::RefNe => {
                        unreachable!("only relational operators use compareTo FIR")
                    }
                };
                return Ok(FirExprKind::ComparisonCall { operation, call });
            }
            return self.source_member_operator_call(expression, convention, lhs, &[rhs]);
        }
        if matches!(source_operation, BinOp::Eq | BinOp::Ne) {
            return self.checked_equality_expression(expression, source_operation, lhs, rhs);
        }
        self.builtin_binary_expression(expression, source_operation, lhs, rhs)
    }

    pub(super) fn checked_equality_expression(
        &mut self,
        expression: ExprId,
        source_operation: BinOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        debug_assert!(matches!(source_operation, BinOp::Eq | BinOp::Ne));
        // The checker records an operand's type before a smart cast where the equality uses it.
        let [lhs_ty, rhs_ty] = self
            .info
            .equality_plans
            .operand_types
            .get(&expression)
            .copied()
            .unwrap_or_else(|| [lhs, rhs].map(|operand| self.info.semantic_ty(operand)))
            .map(equality_operand_type);
        // A primitive-typed call result that carries kotlinc's `EnhancedNullability` (a Java
        // `E!` bound to `Int`, as `ArrayList<Int>.get` returns it) may still be null at run time,
        // so equality compares it as it does `Int?`: a null check, then the unbox. A floating
        // operand stays a plain float: kotlinc compares it by `Number.floatValue` and IEEE order.
        // The checker records the read at the wrapper as an implicit conversion of that operand;
        // lowering only realizes it.
        let enhanced = [(lhs, lhs_ty), (rhs, rhs_ty)].map(|(operand, ty)| {
            (self.info.enhanced_values.contains(&operand) && !matches!(ty, Ty::Float | Ty::Double))
                .then(|| ty.nullable_boxed().filter(|wrapper| *wrapper != ty))
                .flatten()
        });
        let [lhs_ty, rhs_ty] = [enhanced[0].unwrap_or(lhs_ty), enhanced[1].unwrap_or(rhs_ty)];
        // A nullable equality over floating-bounded type parameters is IEEE 754 equality of the
        // bounds, as it is over the floating types themselves.
        let nullable = lhs_ty.is_nullable() || rhs_ty.is_nullable();
        let bounds = [(lhs, lhs_ty), (rhs, rhs_ty)].map(|(operand, ty)| {
            let read = ty.through_nullable_scalar_bound();
            let declared = self.info.semantic_ty(operand).non_null();
            (nullable
                && matches!(read.non_null(), Ty::Float | Ty::Double)
                && declared.ty_param_bound().is_some())
            .then_some(read)
        });
        let [lhs_ty, rhs_ty] = [bounds[0].unwrap_or(lhs_ty), bounds[1].unwrap_or(rhs_ty)];
        crate::trace_compiler!(
            "fir",
            "checked equality expression={expression:?} lhs={lhs_ty:?} rhs={rhs_ty:?}"
        );
        let operation = if source_operation == BinOp::Eq {
            FirBinaryOperation::Equal
        } else {
            FirBinaryOperation::NotEqual
        };
        if self.info.compares_boxes(expression) {
            return Ok(FirExprKind::Equality {
                operation,
                mode: crate::types::EqualityMode::Structural,
                lhs: self.equality_operand(lhs, enhanced[0], None)?,
                rhs: self.equality_operand(rhs, enhanced[1], None)?,
            });
        }
        let nullable_numeric = lhs_ty
            .nullable_primitive()
            .zip(rhs_ty.nullable_primitive())
            .and_then(|(lhs_primitive, rhs_primitive)| {
                Ty::promote(lhs_primitive, rhs_primitive)
                    .map(|comparison| (lhs_primitive, rhs_primitive, comparison))
            });
        if let Some((lhs_primitive, rhs_primitive, comparison)) = nullable_numeric {
            let resolved = |checker: &Self, source: ExprId, ty: Ty| {
                checker.resolved_type(
                    checker.file.expr_span(source).ok_or_else(|| {
                        checker.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    ty,
                )
            };
            return Ok(FirExprKind::NullableNumericComparison {
                operation,
                lhs: self.equality_operand(lhs, enhanced[0], bounds[0])?,
                rhs: self.equality_operand(rhs, enhanced[1], bounds[1])?,
                lhs_primitive: resolved(self, lhs, lhs_primitive)?,
                rhs_primitive: resolved(self, rhs, rhs_primitive)?,
                comparison: resolved(self, expression, comparison)?,
            });
        }

        let match_nullable_against_primitive =
            |nullable_side, nullable_ty: Ty, primitive_side, primitive_ty: Ty, nullable_first| {
                let nullable_prim = nullable_ty.nullable_primitive()?;
                if nullable_prim == primitive_ty {
                    return Some((
                        nullable_side,
                        primitive_side,
                        nullable_prim,
                        primitive_ty,
                        nullable_first,
                    ));
                }
                primitive_ty
                    .is_numeric()
                    .then(|| Ty::promote(nullable_prim, primitive_ty))
                    .flatten()
                    .filter(|&comparison| matches!(comparison, Ty::Float | Ty::Double))
                    .map(|comparison| {
                        (
                            nullable_side,
                            primitive_side,
                            comparison,
                            primitive_ty,
                            nullable_first,
                        )
                    })
            };
        let operands = match_nullable_against_primitive(lhs, lhs_ty, rhs, rhs_ty, true)
            .or_else(|| match_nullable_against_primitive(rhs, rhs_ty, lhs, lhs_ty, false));
        let Some((nullable, primitive, comparison, primitive_source_ty, nullable_first)) = operands
        else {
            return self.builtin_binary_expression(expression, source_operation, lhs, rhs);
        };
        // Unsigned values do not have one JVM slot. A parameter or property of `UInt` is the
        // primitive carrier, while `UInt?` and a `FunctionN` argument are the `kotlin/UInt` box.
        // Unboxing here would compare those as carriers and swap the source operands. The
        // comparison stays in source order; the JVM backend picks `areEqual`, `equals-impl`, or a
        // null-safe unbox from the slots it emits.
        if comparison.is_unsigned() {
            return self.builtin_binary_expression(expression, source_operation, lhs, rhs);
        }
        let comparison_span = self
            .file
            .expr_span(primitive)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let comparison_resolved = self.resolved_type(comparison_span, comparison)?;
        let [nullable_side, primitive_side] = [!nullable_first, nullable_first].map(usize::from);
        let nullable_expr =
            self.equality_operand(nullable, enhanced[nullable_side], bounds[nullable_side])?;
        let mut primitive_expr =
            self.equality_operand(primitive, enhanced[primitive_side], bounds[primitive_side])?;
        if primitive_source_ty != comparison {
            let origin = self
                .body
                .expr(primitive_expr)
                .map(|checked| checked.origin)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            primitive_expr = self.body.add_implicit_conversion(
                primitive_expr,
                comparison_resolved,
                FirConversion {
                    origin,
                    kind: FirConversionKind::NumericWidening {
                        to: comparison_resolved,
                    },
                },
            );
        }
        Ok(FirExprKind::NullablePrimitiveComparison {
            operation,
            nullable: nullable_expr,
            primitive: primitive_expr,
            primitive_ty: comparison_resolved,
            nullable_first,
        })
    }

    /// An equality operand read at `wrapper` when the checker selected that view of it (an
    /// enhanced primitive-typed call result compared as its nullable wrapper), at `bound` when it
    /// is a value of a floating-bounded type parameter, else as checked.
    fn equality_operand(
        &mut self,
        operand: ExprId,
        wrapper: Option<Ty>,
        bound: Option<Ty>,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let value = self.expression(operand)?;
        if let Some(bound) = bound {
            let span = self
                .file
                .expr_span(operand)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let target = self.resolved_type(span, bound)?;
            let actual = self.expression_type(operand)?;
            let cause = self.expression_origin(operand)?;
            let conversion =
                self.selected_value_conversion_from(operand, value, actual, target, cause)?;
            return Ok(self.convert_fir_value(value, target, conversion));
        }
        let Some(wrapper) = wrapper else {
            return Ok(value);
        };
        let span = self
            .file
            .expr_span(operand)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let to = self.resolved_type(span, wrapper)?;
        let origin = self
            .body
            .expr(value)
            .map(|checked| checked.origin)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        Ok(self.body.add_implicit_conversion(
            value,
            to,
            FirConversion {
                origin,
                kind: FirConversionKind::NullabilityWidening { to },
            },
        ))
    }

    pub(super) fn builtin_binary_expression(
        &mut self,
        expression: ExprId,
        operation: BinOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let lhs_type = self.expression_type(lhs)?;
        let rhs_type = self.expression_type(rhs)?;
        // Equality between two different primitive numbers (reachable only through smart casts,
        // `a is Int && b is Long && a == b`) compares at their common numeric type, as arithmetic
        // and ordering do; equality of one primitive type compares that type directly.
        let promotes_operands = match operation {
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::Rem
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge => true,
            BinOp::Eq | BinOp::Ne => {
                lhs_type.get().canonical_semantic() != rhs_type.get().canonical_semantic()
            }
            BinOp::And | BinOp::Or | BinOp::RefEq | BinOp::RefNe => false,
        };
        let logical = matches!(operation, BinOp::And | BinOp::Or);
        let operation = match operation {
            BinOp::Add => FirBinaryOperation::Add,
            BinOp::Sub => FirBinaryOperation::Subtract,
            BinOp::Mul => FirBinaryOperation::Multiply,
            BinOp::Div => FirBinaryOperation::Divide,
            BinOp::Rem => FirBinaryOperation::Remainder,
            BinOp::Eq => FirBinaryOperation::Equal,
            BinOp::Ne => FirBinaryOperation::NotEqual,
            BinOp::Lt => FirBinaryOperation::Less,
            BinOp::Le => FirBinaryOperation::LessOrEqual,
            BinOp::Gt => FirBinaryOperation::Greater,
            BinOp::Ge => FirBinaryOperation::GreaterOrEqual,
            BinOp::And => FirBinaryOperation::BooleanAnd,
            BinOp::Or => FirBinaryOperation::BooleanOr,
            BinOp::RefEq => FirBinaryOperation::ReferentialEqual,
            BinOp::RefNe => FirBinaryOperation::ReferentialNotEqual,
        };
        // A logical operand is read as the `Boolean` it is, which unboxes one typed by a parameter
        // bounded by `Boolean`.
        let promoted = promotes_operands
            .then(|| {
                Ty::promote(
                    lhs_type.get().through_scalar_bound(),
                    rhs_type.get().through_scalar_bound(),
                )
            })
            .flatten()
            .or(logical.then_some(Ty::Boolean))
            .map(|ty| {
                self.resolved_type(
                    self.file
                        .expr_span(expression)
                        .expect("a checked binary expression has a source span"),
                    ty,
                )
            })
            .transpose()?;
        // kotlinc compares by the left operand. A value of an unsigned-bounded type parameter is a
        // reference there; an unsigned left operand takes the other as `equals(Any?)` does. So the
        // right operand of such an equality is consumed as `Any?`, and the left one when it is
        // itself of such a parameter.
        let equality = matches!(
            operation,
            FirBinaryOperation::Equal | FirBinaryOperation::NotEqual
        );
        let [left_reference, right_reference] = [lhs_type, rhs_type]
            .map(|ty| equality && ty.get().is_unsigned_bounded_type_parameter());
        // Without a common numeric type, an operand of a scalar-bounded type parameter is still
        // consumed as that scalar. Unsigned values keep the reference they are compared as.
        let target =
            |ty: ResolvedTy, reference: bool| -> Result<Option<ResolvedTy>, BodyCheckFailure> {
                if reference {
                    let any = ResolvedTy::new(Ty::nullable(Ty::obj("kotlin/Any")));
                    return Ok(Some(any.expect("Any? is a publishable FIR type")));
                }
                let scalar = ty.get().through_scalar_bound();
                if promoted.is_some() || scalar == ty.get() || scalar.is_unsigned() {
                    return Ok(promoted);
                }
                let span = self.file.expr_span(expression);
                self.resolved_type(
                    span.expect("a checked binary expression has a source span"),
                    scalar,
                )
                .map(Some)
            };
        let (lhs_target, rhs_target) = (
            target(lhs_type, left_reference)?,
            target(rhs_type, left_reference || right_reference)?,
        );
        self.checked_binary_expression_at_targets(
            operation,
            BinaryOperand {
                source: lhs,
                ty: lhs_type,
                target: lhs_target,
            },
            BinaryOperand {
                source: rhs,
                ty: rhs_type,
                target: rhs_target,
            },
            super::compiler_intrinsics::primitive_arithmetic(operation).and_then(|operation| {
                crate::ir::ZeroDivisorCheck::for_primitive(
                    operation,
                    self.info.semantic_ty(expression),
                )
            }),
        )
    }

    fn checked_binary_expression_at_targets(
        &mut self,
        operation: FirBinaryOperation,
        lhs: BinaryOperand,
        rhs: BinaryOperand,
        zero_divisor: Option<crate::ir::ZeroDivisorCheck>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let operand =
            |checker: &mut Self, operand: BinaryOperand| -> Result<FirExprId, BodyCheckFailure> {
                let BinaryOperand {
                    source,
                    ty: actual,
                    target,
                } = operand;
                let value = checker.expression(source)?;
                let cause = checker.expression_origin(source)?;
                // Binary operands are value positions. A Unit-returning call is effect-only at its
                // callable boundary, so publish the language-level Unit materialization explicitly;
                // common lowering must not infer that requirement from the eventual operation.
                let unit_value = actual.get().canonical_semantic() == Ty::Unit;
                let Some(target) = target.or(unit_value.then_some(actual)) else {
                    return Ok(value);
                };
                // The expression's semantic type may already be the smart-cast target while its source
                // value still occupies a nullable/platform reference slot. Consume the resolver's exact
                // selected boundary as call arguments do; comparing only `actual == target` loses the
                // required unbox on primitive operators inside a non-null branch.
                let conversion =
                    checker.selected_value_conversion_from(source, value, actual, target, cause)?;
                Ok(checker.convert_fir_value(value, target, conversion))
            };
        let lhs = operand(self, lhs)?;
        let rhs = operand(self, rhs)?;
        if matches!(
            operation,
            FirBinaryOperation::Equal | FirBinaryOperation::NotEqual
        ) {
            let lhs_ty = self
                .body
                .expr(lhs)
                .expect("the equality operand was just built")
                .ty
                .get();
            let rhs_ty = self
                .body
                .expr(rhs)
                .expect("the equality operand was just built")
                .ty
                .get();
            return Ok(FirExprKind::Equality {
                operation,
                mode: crate::types::EqualityMode::of_source_operands(lhs_ty, rhs_ty),
                lhs,
                rhs,
            });
        }
        Ok(FirExprKind::Binary {
            operation,
            lhs,
            rhs,
            zero_divisor,
            source_operator: true,
        })
    }
}
