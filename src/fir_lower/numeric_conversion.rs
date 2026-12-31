//! Lowering of checker-selected numeric conversions.

use super::BodyLowering;
use crate::ir::{ExprId, IrExpr, IrTypeOp};
use crate::types::Ty;

impl BodyLowering<'_> {
    /// Converts a value of `source_type` to the numeric type the checker selected.
    pub(super) fn lower_checked_numeric_conversion(
        &mut self,
        expression: ExprId,
        source_type: Ty,
        to: Ty,
    ) -> ExprId {
        // A platform receiver is read as its own primitive first, so kotlinc unboxes a
        // `Double!` with `doubleValue()` whatever it converts to. A value of a scalar-bounded
        // type parameter is first the scalar its bound leads to. That primitive is then
        // converted.
        let receiver = source_type.platform_lower_bound();
        let scalar = source_type.through_scalar_bound();
        let operand =
            if source_type.is_platform_nullable() && receiver.is_jvm_scalar() && receiver != to {
                self.lower_numeric_conversion(expression, receiver)
            } else {
                self.coerce_to_declared(expression, source_type, scalar)
            };
        if scalar != source_type && scalar == to {
            operand
        } else {
            self.lower_numeric_conversion(operand, to)
        }
    }

    pub(super) fn lower_numeric_conversion(&mut self, operand: ExprId, to: Ty) -> ExprId {
        self.ir
            .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, to))
    }
}
