//! Lowering of Kotlin's IEEE-754 `==`/`!=` when a floating operand is nullable.
//!
//! fir2ir builds `ieee754equals` for an equality between two operands of one floating type,
//! whatever their nullability. The null handling is part of that operation, so common IR keeps it
//! as one operation over both operands in source order instead of expanding null tests; a target
//! chooses its realization (kotlinc's JVM backend calls a typed `Intrinsics.areEqual`).

use crate::fir::{FirBinaryOperation, FirExprId};
use crate::ir::{Callee, ExprId, IrExpr, IrIntrinsic};
use crate::types::Ty;

use super::{BodyLowering, FirLoweringFailure};

/// Whether an equality compared as `comparison` is IEEE-754 floating equality.
pub(super) fn is_floating(comparison: Ty) -> bool {
    matches!(comparison, Ty::Float | Ty::Double)
}

impl BodyLowering<'_> {
    /// Lower a nullable-vs-primitive floating equality, safely converting a narrower nullable
    /// box (e.g. `Float? == Double`) before delegating to `Ieee754Equals`.
    pub(super) fn nullable_primitive_floating_equality(
        &mut self,
        expression: FirExprId,
        operation: FirBinaryOperation,
        nullable: FirExprId,
        primitive: FirExprId,
        target: Ty,
        nullable_first: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        let nullable_prim = self
            .body
            .expr(nullable)
            .ok_or(FirLoweringFailure::MissingExpression(nullable))?
            .ty
            .get()
            .nullable_primitive();
        let lower_nullable = |lowering: &mut Self, source: FirExprId| {
            let value = lowering.expression(source)?;
            match nullable_prim {
                Some(prim) if prim != target => {
                    lowering.safe_numeric_conversion(source, value, prim, target)
                }
                _ => Ok(value),
            }
        };
        let (lhs, rhs) = if nullable_first {
            (lower_nullable(self, nullable)?, self.expression(primitive)?)
        } else {
            (self.expression(primitive)?, lower_nullable(self, nullable)?)
        };
        self.floating_equality(expression, operation, lhs, rhs, target)
    }

    /// Lower a nullable numeric comparison promoted to `Float` or `Double` via
    /// `safe_numeric_conversion` on any narrower operand, then `Ieee754Equals`.
    pub(super) fn nullable_numeric_floating_equality(
        &mut self,
        expression: FirExprId,
        operation: FirBinaryOperation,
        lhs: (FirExprId, Ty),
        rhs: (FirExprId, Ty),
        target: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let lower_side = |lowering: &mut Self, (source, prim): (FirExprId, Ty)| {
            let value = lowering.expression(source)?;
            if prim == target {
                Ok(value)
            } else {
                lowering.safe_numeric_conversion(source, value, prim, target)
            }
        };
        let lhs_value = lower_side(self, lhs)?;
        let rhs_value = lower_side(self, rhs)?;
        self.floating_equality(expression, operation, lhs_value, rhs_value, target)
    }

    /// `lhs == rhs` (or `!=`) of the floating type `operand`, with each operand's own nullability.
    pub(super) fn floating_equality(
        &mut self,
        expression: FirExprId,
        operation: FirBinaryOperation,
        lhs: ExprId,
        rhs: ExprId,
        operand: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let equal = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::Ieee754Equals { operand },
                ret: Ty::Boolean,
            }),
            dispatch_receiver: None,
            args: vec![lhs, rhs],
        });
        // The negation of `!=` is built at the same offsets; the equality marks the line itself.
        let line = self.body.expression_debug_lines(expression).source;
        if line != 0 {
            self.ir.set_source_line(equal, line);
        }
        if operation == FirBinaryOperation::Equal {
            return Ok(equal);
        }
        // Boolean negation, as a builtin `Boolean.not()` realizes it.
        Ok(self.ir.add_negation(equal))
    }
}
