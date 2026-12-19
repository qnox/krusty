//! The read of a number out of an erased generic result, as a `Number` conversion call.
//!
//! A call whose declared result is a type parameter produces a reference. Where the checker
//! committed it to a numeric type, the value is the reference read as that number: on the JVM
//! through `Number.toX`, so any `Number` subclass converts as its own conversion decides. A target
//! that has no representation of its own for that read realizes it here, as the call resolution
//! selected on the reference cast to `Number`.

use crate::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use crate::types::Ty;

/// Replace each not-null assertion of a declaration's erased numeric result with the selected
/// `Number` conversion called on the reference cast to `Number`. A reproduced kotlinc defect that
/// reads the exact wrapper leaves the assertion alone.
pub fn realize(ir: &mut IrFile) {
    if ir
        .reference
        .has(crate::kotlin_version::Quirk::GenericNumberAssertionChecksExactWrapper)
    {
        return;
    }
    let number = Ty::obj_name(crate::types::wk::number());
    for expression in 0..ir.exprs.len() {
        let IrExpr::NotNullAssert { operand, check } = ir.exprs[expression].clone() else {
            continue;
        };
        let Some(target) = asserted_number(ir, operand) else {
            continue;
        };
        let Some(conversion) = ir.number_runtime.conversion(target).cloned() else {
            continue;
        };
        let IrExpr::TypeOp { arg: erased, .. } = ir.expr(operand).clone() else {
            continue;
        };
        let asserted = ir.add_expr(IrExpr::NotNullAssert {
            operand: erased,
            check,
        });
        ir.set_logical_type(asserted, Ty::obj_name(crate::types::wk::any()));
        let cast = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, asserted, number));
        ir.set_logical_type(cast, number);
        let call = super::counted_loops::member_call(ir, &conversion, cast);
        ir.exprs[expression] = ir.exprs[call as usize].clone();
    }
}

/// The numeric type read when `operand` is the declaration-result coercion of an erased generic
/// result to a nullable number.
fn asserted_number(ir: &IrFile, operand: ExprId) -> Option<Ty> {
    if !ir.declaration_result_coercions.contains(&operand) {
        return None;
    }
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        type_operand,
        ..
    } = ir.expr(operand)
    else {
        return None;
    };
    let primitive = type_operand.nullable_primitive()?;
    primitive.is_numeric().then_some(primitive)
}
