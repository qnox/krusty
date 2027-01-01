//! A value of a value class written up to `Any` and cast straight back.
//!
//! kotlinc casts the operand itself in `(x as Any?) as X`: the value is never boxed for the upcast
//! and the cast back checks what a direct `x as X` checks.

use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::kotlin_version::Quirk;
use krusty::types::{wk, Ty, TypeName};

use super::Under;

/// Make each cast back to a value class read the operand under the upcasts to `Any` written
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
        let arg = *arg;
        let non_null = !type_operand.is_nullable();
        let mut operand = arg;
        while let Some(inner) = upcast_to_any(ir, operand) {
            operand = inner;
        }
        let same_class = ir
            .logical_type(operand)
            .is_some_and(|ty| ty.non_null().obj_internal() == Some(target));
        if non_null && ir.written_casts.contains(&id) {
            narrow_generic_read(ir, operand, target);
        }
        if operand != arg && same_class {
            // The cast takes the form of a direct `x as X`, which the checker proves from the
            // operand's own class; the representation pass then treats the two alike.
            let IrExpr::TypeOp {
                arg,
                upcast,
                same_erased_upper_bound,
                ..
            } = &mut ir.exprs[id as usize]
            else {
                unreachable!("matched as a type operation above");
            };
            *arg = operand;
            *upcast = true;
            *same_erased_upper_bound = true;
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

/// A generic slot read cast to a non-null value class is that class from the read on: kotlinc
/// unboxes it without the null test a read at the slot's own nullable type needs.
fn narrow_generic_read(ir: &mut IrFile, read: ExprId, target: TypeName) {
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        type_operand,
        ..
    } = &ir.exprs[read as usize]
    else {
        return;
    };
    let narrowed = type_operand.non_null();
    let from_erased_slot = type_operand.is_nullable()
        && narrowed.obj_internal() == Some(target)
        && ir
            .node_types()
            .physical(*arg)
            .is_some_and(|physical| physical.is_erased_top());
    if !from_erased_slot {
        return;
    }
    if let IrExpr::TypeOp { type_operand, .. } = &mut ir.exprs[read as usize] {
        *type_operand = narrowed;
    }
}
