//! A value of a value class written up to `Any` and cast straight back.
//!
//! kotlinc casts the operand itself in `(x as Any?) as X`: the value is never boxed for the upcast
//! and the cast back checks what a direct `x as X` checks.

use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::kotlin_version::Quirk;
use krusty::types::{wk, Ty};

use super::Under;

/// Replace each cast back to a value class with the operand under the upcasts to `Any` written
/// before it.
pub(super) fn fold(ir: &mut IrFile, under: &Under) {
    for id in 0..ir.exprs.len() as ExprId {
        let IrExpr::TypeOp {
            op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
            arg,
            type_operand,
            ..
        } = &ir.exprs[id as usize]
        else {
            continue;
        };
        let Some(target) = type_operand
            .non_null()
            .obj_internal()
            .filter(|name| under.contains_key(name))
        else {
            continue;
        };
        if !ir.written_casts.contains(&id) {
            continue;
        }
        let mut operand = *arg;
        while let Some(inner) = upcast_to_any(ir, operand) {
            operand = inner;
        }
        let same_class = ir
            .logical_type(operand)
            .is_some_and(|ty| ty.non_null().obj_internal() == Some(target));
        if operand != *arg && same_class {
            // A direct `x as X` of an `X?` leaves no cast behind: the value is read out of its
            // box wherever the carrier is wanted.
            ir.exprs[id as usize] = IrExpr::Block {
                stmts: vec![],
                value: Some(operand),
            };
            ir.written_casts.remove(&id);
        }
    }
}

/// The operand of a written upcast to `Any` or `Any?` that keeps no null check.
fn upcast_to_any(ir: &IrFile, id: ExprId) -> Option<ExprId> {
    let IrExpr::TypeOp {
        op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
        arg,
        type_operand,
        upcast: true,
        ..
    } = &ir.exprs[id as usize]
    else {
        return None;
    };
    let keeps_no_check = type_operand.is_nullable()
        || !ir.logical_type(*arg).is_some_and(|ty: Ty| ty.is_nullable())
        || ir
            .reference
            .has(Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull);
    (ir.written_casts.contains(&id)
        && type_operand.non_null().obj_internal() == Some(wk::any())
        && keeps_no_check)
        .then_some(*arg)
}
