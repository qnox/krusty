//! Which divisions the machine can be handed directly, because the divisor is a constant.
//!
//! Cranelift replaces a division by a constant with a multiply or shifts, so such a division is
//! emitted in place: it needs neither the zero check nor the runtime helper.

use cranelift_codegen::ir::{Function, InstructionData, Opcode, Value, ValueDef};

/// Whether `divisor` is a constant for which the signed machine division is total: not zero, which
/// throws, and not `-1`, which the machine cannot compute for the smallest dividend.
pub(super) fn is_total_constant_divisor(function: &Function, divisor: Value) -> bool {
    matches!(signed_constant(function, divisor), Some(value) if value != 0 && value != -1)
}

/// The signed value of an integer constant, looking through the widening of a narrower one.
fn signed_constant(function: &Function, value: Value) -> Option<i64> {
    let ValueDef::Result(instruction, _) = function.dfg.value_def(value) else {
        return None;
    };
    match function.dfg.insts[instruction] {
        InstructionData::UnaryImm {
            opcode: Opcode::Iconst,
            imm,
        } => {
            let unused = 64 - function.dfg.value_type(value).bits();
            Some((imm.bits() << unused) >> unused)
        }
        InstructionData::Unary {
            opcode: Opcode::Sextend,
            arg,
        } => signed_constant(function, arg),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_codegen::cursor::{Cursor, FuncCursor};
    use cranelift_codegen::ir::{types, InstBuilder};

    #[test]
    fn a_constant_divisor_is_total_unless_it_is_zero_or_minus_one() {
        let mut function = Function::new();
        let block = function.dfg.make_block();
        let unknown = function.dfg.append_block_param(block, types::I32);
        function.layout.append_block(block);
        let mut cursor = FuncCursor::new(&mut function);
        cursor.goto_bottom(block);
        let three = cursor.ins().iconst(types::I32, 3);
        let zero = cursor.ins().iconst(types::I32, 0);
        let minus_one = cursor.ins().iconst(types::I32, 0xffff_ffff);
        let smallest = cursor.ins().iconst(types::I32, 0x8000_0000);
        let widened = cursor.ins().sextend(types::I64, three);
        let widened_minus_one = cursor.ins().sextend(types::I64, minus_one);

        let answers = [
            three,
            smallest,
            widened,
            zero,
            minus_one,
            widened_minus_one,
            unknown,
        ]
        .map(|divisor| is_total_constant_divisor(&function, divisor));

        assert_eq!(answers, [true, true, true, false, false, false, false]);
    }
}
