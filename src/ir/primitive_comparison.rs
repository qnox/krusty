//! The comparison a relational operator on two built-in numbers really asks.
//!
//! `a < b` is Kotlin's `compareTo` operator, so the checker models it as the three-way
//! `PrimitiveCompare` of the two operands tested against the integer literal `0`. That result exists
//! only to be tested: every backend answers the same question with one direct comparison of the
//! operands, and none should reach for a runtime helper that materializes `-1`, `0` or `1` first.

use super::{Callee, IrBinOp, IrConst, IrExpr, IrFile, IrIntrinsic};
use crate::types::Ty;

/// A `compare(receiver, argument) <op> 0` reduced to the comparison it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectPrimitiveCompare {
    pub receiver: u32,
    pub argument: u32,
    /// The comparison to apply to the two operands directly.
    pub op: IrBinOp,
    /// The common carrier the frontend selected for the two operands.
    pub operand: Ty,
}

/// Unwrap `compare(a, b) <op> 0` to `(a, b, direct_op)` for the signed numeric types (`Byte`,
/// `Short`, `Int`, `Long`, `Float`, `Double`).
///
/// `None` unless one side is the primitive three-way comparison and the other is the integer literal
/// `0` — the only shape in which that result is meaningful. With the zero on the LEFT the
/// comparison reverses (`0 < compare(a, b)` is `a > b`), so the operator is flipped rather than the
/// operands, which keeps evaluation order.
///
/// kotlinc's direct comparison intrinsics (`lessFunByOperandType`) cover only the signed numeric
/// types. `Boolean` and `Char` orderings stay `compareTo` calls (`Boolean.compare` /
/// `Intrinsics.compare(II)I`) tested against zero so `ConstantConditionElimination` does not fold
/// local `Char` constants before `StackPeepholeOptimizationsTransformer` simplifies the jump to
/// `if_icmp<cond>`.
pub fn direct_primitive_compare(
    ir: &IrFile,
    mut value_ty: impl FnMut(u32) -> Ty,
    op: IrBinOp,
    lhs: u32,
    rhs: u32,
) -> Option<DirectPrimitiveCompare> {
    use IrBinOp::*;
    if !matches!(op, Lt | Le | Gt | Ge | Eq | Ne) {
        return None;
    }
    let zero = |e: u32| matches!(ir.expr(e), IrExpr::Const(IrConst::Int(0)));
    let (compared, direct) = if zero(rhs) {
        (lhs, op)
    } else if zero(lhs) {
        let flipped = match op {
            Lt => Gt,
            Le => Ge,
            Gt => Lt,
            Ge => Le,
            same => same,
        };
        (rhs, flipped)
    } else {
        return None;
    };
    let IrExpr::Call {
        callee: call_callee,
        dispatch_receiver: Some(receiver),
        args,
        ..
    } = ir.expr(compared)
    else {
        return None;
    };
    let Callee::Intrinsic {
        operation:
            IrIntrinsic::PrimitiveCompare {
                relational_operator: true,
                operand,
            },
        ..
    } = &**call_callee
    else {
        return None;
    };
    let [argument] = args.as_slice() else {
        return None;
    };
    if !operand.is_numeric() || value_ty(*receiver) == Ty::Char || value_ty(*argument) == Ty::Char {
        return None;
    }
    Some(DirectPrimitiveCompare {
        receiver: *receiver,
        argument: *argument,
        op: direct,
        operand: *operand,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_compare(ir: &mut IrFile, operand: Ty, receiver: u32, argument: u32) -> u32 {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::PrimitiveCompare {
                    operand,
                    relational_operator: true,
                },
                ret: Ty::Int,
            }),
            dispatch_receiver: Some(receiver),
            args: vec![argument],
        })
    }

    #[test]
    fn char_and_boolean_orderings_stay_three_way_compare_calls() {
        let mut ir = IrFile::default();
        let a = ir.add_expr(IrExpr::Const(IrConst::Char(u16::MAX)));
        let b = ir.add_expr(IrExpr::Const(IrConst::Char(0)));
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let char_cmp = add_compare(&mut ir, Ty::Int, a, b);
        assert_eq!(
            direct_primitive_compare(
                &ir,
                |expr| if expr == a || expr == b {
                    Ty::Char
                } else {
                    Ty::Int
                },
                IrBinOp::Lt,
                char_cmp,
                zero,
            ),
            None
        );

        let x = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let y = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let int_cmp = add_compare(&mut ir, Ty::Int, x, y);
        assert_eq!(
            direct_primitive_compare(&ir, |_| Ty::Int, IrBinOp::Lt, int_cmp, zero),
            Some(DirectPrimitiveCompare {
                receiver: x,
                argument: y,
                op: IrBinOp::Lt,
                operand: Ty::Int,
            })
        );
        assert_eq!(
            direct_primitive_compare(&ir, |_| Ty::Int, IrBinOp::Lt, zero, int_cmp),
            Some(DirectPrimitiveCompare {
                receiver: x,
                argument: y,
                op: IrBinOp::Gt,
                operand: Ty::Int,
            })
        );

        let p = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let q = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let bool_cmp = add_compare(&mut ir, Ty::Boolean, p, q);
        assert_eq!(
            direct_primitive_compare(&ir, |_| Ty::Boolean, IrBinOp::Lt, bool_cmp, zero),
            None
        );
    }
}
