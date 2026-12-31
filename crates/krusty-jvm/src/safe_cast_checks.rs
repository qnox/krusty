//! The null check of an `as?` from an inline-class operand to a primitive.
//!
//! kotlinc's `TypeOperatorLowering` runs the successful branch of such a safe cast through the
//! ordinary non-null cast of the operand, which boxes it and checks the box for null. Every other
//! operand is cast as it is.

use krusty::ir::{ExprId, IrBindingStability, IrExpr, IrFile, IrTypeOp};

use crate::ir_emit::is_value_class_box_result;

/// Run after value-class lowering, which decides how the operand of each safe cast is carried.
pub(crate) fn realize(ir: &mut IrFile) {
    let casts: Vec<(ExprId, ExprId)> = ir
        .whens
        .safe_casts
        .keys()
        .filter_map(|&when| inline_class_to_primitive(ir, when))
        .collect();
    for (cast, operand) in casts {
        if let IrExpr::TypeOp { op, .. } = &mut ir.exprs[cast as usize] {
            *op = IrTypeOp::CastNonNull;
        }
        ir.written_casts.insert(cast);
        // The guard tested a stable binding, which the check and the cast each read again.
        ir.binding_read_stability
            .insert(operand, IrBindingStability::Stable);
    }
}

/// The successful cast of `when` and its operand, when that operand is an inline class's carrier
/// and the target is a primitive other than the operand's own type.
fn inline_class_to_primitive(ir: &IrFile, when: ExprId) -> Option<(ExprId, ExprId)> {
    let IrExpr::When { branches, .. } = ir.expr(when) else {
        return None;
    };
    let [(Some(_), cast), (None, _)] = branches.as_slice() else {
        return None;
    };
    let IrExpr::TypeOp {
        op: IrTypeOp::Cast,
        arg,
        type_operand,
        ..
    } = *ir.expr(*cast)
    else {
        return None;
    };
    let target = type_operand.non_null();
    if !crate::ir_emit::ir_ty_to_jvm(&target).is_jvm_scalar() {
        return None;
    }
    let unsigned = ir
        .logical_type(arg)
        .is_some_and(|ty| ty.is_unsigned() && ty.non_null() != target);
    (unsigned || is_value_class_box_result(ir, arg)).then_some((*cast, arg))
}
