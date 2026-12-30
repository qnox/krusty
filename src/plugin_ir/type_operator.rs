//! `is`, `!is`, `as`, `as?` and the casts a smart cast inserts, as kotlinc's IR writes them.

use krusty_plugin_api::ir::{ExpressionIr, ExpressionKind, TypeOperator, TypeOperatorIr};

use super::function::BodyEncoder;
use super::Refusal;
use crate::diag::Span;
use crate::fir::{FirExprId, FirTypeOperation};
use crate::types::Ty;

impl BodyEncoder<'_, '_> {
    pub(super) fn type_operation(
        &mut self,
        operation: FirTypeOperation,
        operand: FirExprId,
        target: crate::fir::ResolvedTy,
        ty: Ty,
        span: Span,
    ) -> Result<ExpressionKind, Refusal> {
        let operator = match operation {
            FirTypeOperation::Is(_) => TypeOperator::InstanceOf,
            FirTypeOperation::NotIs(_) => TypeOperator::NotInstanceOf,
            FirTypeOperation::Cast(plan) | FirTypeOperation::SafeCast(plan) => {
                if plan.narrowed_operand.is_some() || plan.declared_operand.is_some() {
                    return Err(self.refuse(span, "a cast of a value a smart cast narrowed"));
                }
                if matches!(operation, FirTypeOperation::Cast(_)) {
                    TypeOperator::Cast
                } else {
                    TypeOperator::SafeCast
                }
            }
            FirTypeOperation::NotNullAssertion => {
                return Err(self.refuse(span, "the `!!` operator"))
            }
        };
        let argument = self.expression(operand)?;
        Ok(ExpressionKind::TypeOperator(Box::new(TypeOperatorIr {
            operator,
            type_operand: self.ty(target.get(), span)?,
            ty: self.ty(ty, span)?,
            argument,
        })))
    }

    /// The cast a smart cast to `to` puts around `argument`.
    pub(super) fn implicit_cast(
        &self,
        argument: ExpressionIr,
        to: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ty = self.ty(to, span)?;
        Ok(ExpressionIr {
            span: argument.span,
            kind: ExpressionKind::TypeOperator(Box::new(TypeOperatorIr {
                operator: TypeOperator::ImplicitCast,
                type_operand: ty.clone(),
                ty,
                argument,
            })),
        })
    }
}
