//! The read of a number out of an erased generic result, as a `Number` conversion call.
//!
//! A call whose declared result is a type parameter produces a reference. Where the checker
//! committed it to a numeric type, the value is the reference read as that number: on the JVM
//! through `Number.toX`, so any `Number` subclass converts as its own conversion decides. A target
//! that has no representation of its own for that read realizes it here, as the call resolution
//! selected on the reference cast to `Number`.

use crate::ir::{ExprId, IrExpr, IrFile, IrTypeOp, NullCheck};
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
        let Some((erased, target, check)) = erased_number_read(ir, expression as ExprId) else {
            continue;
        };
        let Some(conversion) = ir.number_runtime.conversion(target).cloned() else {
            continue;
        };
        let value = match check {
            Some(check) => {
                let asserted = ir.add_expr(IrExpr::NotNullAssert {
                    operand: erased,
                    check,
                });
                ir.set_logical_type(asserted, Ty::obj_name(crate::types::wk::any()));
                asserted
            }
            None => erased,
        };
        let cast = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, value, number));
        ir.set_logical_type(cast, number);
        let call = super::counted_loops::member_call(ir, &conversion, cast);
        // The call takes the place of the read: the facts keyed by the read's node move with it.
        ir.exprs[expression] = ir.exprs[call as usize].clone();
        ir.declaration_result_coercions
            .remove(&(expression as ExprId));
        if let Some(params) = ir.call_declared_params.remove(&call) {
            ir.call_declared_params.insert(expression as ExprId, params);
        }
        if let Some(result) = ir.call_declared_ret.remove(&call) {
            ir.call_declared_ret.insert(expression as ExprId, result);
        }
    }
}

/// The erased generic result a numeric read at `expression` consumes, the numeric type it reads
/// and, for `f<T>()!!`, the not-null check of that assertion. Two shapes read an erased result as
/// a number: the assertion of a nullable substitution, and a non-null numeric substitution.
fn erased_number_read(ir: &IrFile, expression: ExprId) -> Option<(ExprId, Ty, Option<NullCheck>)> {
    match ir.expr(expression) {
        IrExpr::NotNullAssert { operand, check } => {
            let (erased, target) = declaration_number(ir, *operand, true)?;
            Some((erased, target, Some(check.clone())))
        }
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            ..
        } => {
            let (erased, target) = declaration_number(ir, expression, false)?;
            Some((erased, target, None))
        }
        _ => None,
    }
}

/// The erased call result and numeric type of a declaration-result coercion `coercion` to a
/// numeric type, nullable or not as `nullable` says.
fn declaration_number(ir: &IrFile, coercion: ExprId, nullable: bool) -> Option<(ExprId, Ty)> {
    if !ir.declaration_result_coercions.contains(&coercion) {
        return None;
    }
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        type_operand,
        ..
    } = ir.expr(coercion)
    else {
        return None;
    };
    let primitive = if nullable {
        type_operand.nullable_primitive()?
    } else if type_operand.is_nullable() {
        return None;
    } else {
        *type_operand
    };
    if !primitive.is_numeric() {
        return None;
    }
    ir.declared_call_result(*arg)
        .is_some_and(|declared| declared.non_null().is_ty_param())
        .then_some((*arg, primitive))
}
