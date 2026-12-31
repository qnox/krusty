//! `is`, `!is`, `as`, `as?` and the casts a smart cast inserts, as kotlinc's IR writes them.

use krusty_plugin_api::ir::{
    BlockOrigin, ExpressionIr, ExpressionKind, StatementIr, TypeOperator, TypeOperatorIr,
};

use super::function::BodyEncoder;
use super::Refusal;
use crate::diag::Span;
use crate::fir::{FirExprId, FirExprKind, FirReceiver, FirTypeOperation};
use crate::types::{Ty, TyKind};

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
        self.implicit_operator(TypeOperator::ImplicitCast, argument, to, span)
    }

    /// The assertion kotlinc commits a Java value of unknown nullability to a non-null type with.
    pub(super) fn implicit_not_null(
        &self,
        argument: ExpressionIr,
        to: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        self.implicit_operator(TypeOperator::ImplicitNotNull, argument, to, span)
    }

    /// A member access's dispatch receiver and its type. A receiver of unknown nullability is
    /// asserted not to be `null`.
    pub(super) fn dispatch_value(
        &mut self,
        receiver: &FirReceiver,
        span: Span,
    ) -> Result<(ExpressionIr, Ty), Refusal> {
        let value = self.converted(receiver.value, receiver.conversion, span)?;
        let ty = self.converted_ty(receiver.value, receiver.conversion, span)?;
        match ty.kind() {
            TyKind::PlatformNullable(inner) => {
                Ok((self.implicit_not_null(value, inner, span)?, inner))
            }
            _ => Ok((value, ty)),
        }
    }

    /// `value` where its consumer takes `Unit`, or nothing at all: kotlinc's IR spells the
    /// coercion of every value that is neither `Unit` nor never there. A braced block is typed
    /// `Unit` itself and coerces its last value, as fir2ir builds a discarded branch or a
    /// `finally`.
    pub(super) fn discarded(
        &mut self,
        value: FirExprId,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let mut encoded = self.expression(value)?;
        // An increment's block is a value of its own, coerced as a whole wherever its value is
        // dropped, though checked FIR may already have dropped it.
        if let ExpressionKind::Block(block) = &encoded.kind {
            if matches!(block.origin, BlockOrigin::Update(_))
                && block.ty != self.ty(Ty::Unit, span)?
            {
                return self.coerced_to_unit(encoded, span);
            }
        }
        let last = match self.observed.body.expr(value).map(|value| &value.kind) {
            Some(FirExprKind::Block { result, .. }) => *result,
            _ => None,
        };
        if self.is_unit_or_nothing(last.unwrap_or(value)) {
            return Ok(encoded);
        }
        if let (Some(_), ExpressionKind::Block(block)) = (last, &mut encoded.kind) {
            block.ty = self.ty(Ty::Unit, span)?;
            if let Some(StatementIr::Expression(result)) = block.statements.pop() {
                let coerced = self.coerced_to_unit(result, span)?;
                block.statements.push(StatementIr::Expression(coerced));
            }
            return Ok(encoded);
        }
        self.coerced_to_unit(encoded, span)
    }

    fn coerced_to_unit(&self, value: ExpressionIr, span: Span) -> Result<ExpressionIr, Refusal> {
        self.implicit_operator(TypeOperator::ImplicitCoercionToUnit, value, Ty::Unit, span)
    }

    fn implicit_operator(
        &self,
        operator: TypeOperator,
        argument: ExpressionIr,
        to: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ty = self.ty(to, span)?;
        Ok(ExpressionIr {
            span: argument.span,
            kind: ExpressionKind::TypeOperator(Box::new(TypeOperatorIr {
                operator,
                type_operand: ty.clone(),
                ty,
                argument,
            })),
        })
    }
}
