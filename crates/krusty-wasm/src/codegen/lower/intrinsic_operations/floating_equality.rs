//! Kotlin's IEEE 754 `==` over floating operands, either of which may be a nullable box.

use super::*;

impl Body<'_> {
    /// `left == right` at the floating type `operand`: two nulls are equal, a null never equals a
    /// number, and two numbers compare by IEEE 754 (`NaN != NaN`, `-0.0 == 0.0`). An operand whose
    /// checked type is carried as a reference is the box of `operand`, or null.
    pub(super) fn ieee_equality(
        &mut self,
        operand: Ty,
        left: u32,
        right: u32,
    ) -> Result<(), Unsupported> {
        let operand = operand.canonical_semantic();
        let Some(number) = carrier(operand)?.filter(|_| matches!(operand, Ty::Float | Ty::Double))
        else {
            return Err(format!(
                "an IEEE equality whose operand is not floating-point (`{}`)",
                describe(operand)
            ));
        };
        let Some(Opcode::Plain(equal)) = opcode(IrBinOp::Eq, number, false) else {
            return Err("an IEEE equality with no floating instruction".into());
        };
        let mut sides = Vec::with_capacity(2);
        for side in [left, right] {
            let Some(checked) = self.type_of(side)? else {
                // A side that does not complete: emit up to it and stop.
                self.expression(side)?;
                return Ok(());
            };
            // A value of a type parameter is compared as the floating type its bounds lead to.
            let mut compared = checked.non_null().canonical_semantic();
            while let Some(bound) = compared.ty_param_bound() {
                compared = bound.non_null().canonical_semantic();
            }
            if compared != operand {
                return Err(
                    "an IEEE equality whose checked operands do not match its floating type".into(),
                );
            }
            let boxed = matches!(carrier(checked)?, Some(ValType::Ref { .. }));
            let slot_ty = if boxed {
                carrier(checked)?.unwrap_or(number)
            } else {
                number
            };
            self.value(side, if boxed { checked } else { operand })?;
            let slot = self.local(slot_ty);
            self.code.local_set(slot);
            sides.push((slot, boxed));
        }
        let [(left, left_boxed), (right, right_boxed)] = sides[..] else {
            unreachable!("two IEEE equality operands");
        };
        if !left_boxed && !right_boxed {
            self.code.local_get(left).local_get(right).op(equal);
            return Ok(());
        }
        let null_test = |body: &mut Self, slot: u32, boxed: bool| {
            if boxed {
                body.code.local_get(slot).ref_is_null();
            } else {
                body.code.i32_const(0);
            }
        };
        null_test(self, left, left_boxed);
        null_test(self, right, right_boxed);
        self.code.op(OR32).if_(BlockType::Value(ValType::I32));
        null_test(self, left, left_boxed);
        null_test(self, right, right_boxed);
        self.code.op(AND32).else_();
        for (slot, boxed) in [(left, left_boxed), (right, right_boxed)] {
            self.code.local_get(slot);
            if boxed {
                self.unbox(operand)?;
            }
        }
        self.code.op(equal).end();
        Ok(())
    }
}
