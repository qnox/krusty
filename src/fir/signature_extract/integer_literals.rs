//! Integer-literal leaves in the compact signature graph.

use super::*;
use crate::integer_constant::IntegerConstant;

impl SignatureConstraintExtractor {
    pub(super) fn integer_literal(&mut self, value: i64) -> SigExprId {
        match i32::try_from(value) {
            Ok(value) => self.graph.add_expr(SigExpr::IntegerLiteral(value)),
            Err(_) => self.known(Ty::Int),
        }
    }

    /// The sign on an unsuffixed literal is part of the contextual integer constant. An operator
    /// on any other operand still needs ordinary member selection and establishes no literal fact.
    pub(super) fn signed_unary_integer_literal(
        &mut self,
        operator: UnOp,
        operand: &Expr,
    ) -> Option<SigExprId> {
        let Expr::IntLit(magnitude) = operand else {
            return None;
        };
        let signed = match operator {
            UnOp::Plus => *magnitude,
            UnOp::Neg => magnitude.checked_neg()?,
            UnOp::Not => return None,
        };
        let value = i32::try_from(signed).ok()?;
        Some(self.graph.add_expr(SigExpr::IntegerLiteral(value)))
    }

    pub(super) fn unsigned_integer_literal(&mut self, value: i64) -> SigExprId {
        let constant = u64::try_from(value)
            .ok()
            .map(IntegerConstant::Unsigned)
            .filter(|constant| constant.fits(Ty::UInt));
        match constant {
            Some(IntegerConstant::Unsigned(magnitude)) => self
                .graph
                .add_expr(SigExpr::UnsignedIntegerLiteral(magnitude)),
            _ => self.known(Ty::UInt),
        }
    }
}
