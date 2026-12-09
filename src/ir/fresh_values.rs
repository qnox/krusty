//! Which initializer values a freshly allocated field already holds.
//!
//! Every target allocates a class instance or a static with its storage zeroed: a scalar slot holds
//! its zero (`0`, `0L`, `+0.0`, `false`) and a reference slot holds `null`. kotlinc emits no
//! declaration store of that value, which is observable when a superclass constructor reaches an
//! override that writes the field first. Which slots are scalar is the target's physical
//! representation, so a backend passes that answer in; the rule about the value is shared.

use super::*;

impl IrFile {
    /// Whether a fresh field whose physical slot is scalar (`scalar`) or a reference already holds
    /// the value `expression` stores. A floating zero counts only with its sign bit clear: `-0.0`
    /// is not all-zero bits.
    pub fn holds_fresh_value(&self, scalar: bool, expression: ExprId) -> bool {
        if scalar {
            self.is_scalar_zero(expression)
        } else {
            self.is_null_constant(expression)
        }
    }

    fn is_null_constant(&self, expression: ExprId) -> bool {
        match self.expr(expression) {
            IrExpr::Const(IrConst::Null) => true,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.is_null_constant(*arg),
            _ => false,
        }
    }

    /// `false`, or a zero of any width, signed or unsigned (an unsigned value's slot is its signed
    /// carrier).
    fn is_scalar_zero(&self, expression: ExprId) -> bool {
        match self.expr(expression) {
            IrExpr::Const(IrConst::Boolean(false))
            | IrExpr::Const(IrConst::Byte(0))
            | IrExpr::Const(IrConst::Short(0))
            | IrExpr::Const(IrConst::Int(0))
            | IrExpr::Const(IrConst::Long(0))
            | IrExpr::Const(IrConst::Char(0))
            | IrExpr::Const(IrConst::UByte(0))
            | IrExpr::Const(IrConst::UShort(0))
            | IrExpr::Const(IrConst::UInt(0))
            | IrExpr::Const(IrConst::ULong(0)) => true,
            IrExpr::Const(IrConst::Float(value)) => value.to_bits() == 0,
            IrExpr::Const(IrConst::Double(value)) => value.to_bits() == 0,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.is_scalar_zero(*arg),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scalar_slot_holds_only_a_zero_and_a_reference_slot_only_null() {
        let mut ir = IrFile::default();
        let zeros = [
            IrConst::Boolean(false),
            IrConst::Byte(0),
            IrConst::Short(0),
            IrConst::Int(0),
            IrConst::Long(0),
            IrConst::Char(0),
            IrConst::UByte(0),
            IrConst::UShort(0),
            IrConst::UInt(0),
            IrConst::ULong(0),
            IrConst::Float(0.0),
            IrConst::Double(0.0),
        ];
        let others = [
            IrConst::Null,
            IrConst::Boolean(true),
            IrConst::Int(1),
            IrConst::UInt(1),
            IrConst::Float(-0.0),
            IrConst::Double(-0.0),
        ];
        for (constants, scalar_default) in [(zeros.as_slice(), true), (others.as_slice(), false)] {
            for constant in constants {
                let expression = ir.add_expr(IrExpr::Const(constant.clone()));
                assert_eq!(
                    ir.holds_fresh_value(true, expression),
                    scalar_default,
                    "{constant:?} in a scalar slot"
                );
                assert_eq!(
                    ir.holds_fresh_value(false, expression),
                    *constant == IrConst::Null,
                    "{constant:?} in a reference slot"
                );
            }
        }
    }
}
