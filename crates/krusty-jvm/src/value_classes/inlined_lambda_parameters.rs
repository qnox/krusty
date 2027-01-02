//! kotlinc's conversion of an inlined lambda's parameter whose type is a type parameter bounded by
//! a value class ([`Quirk::JvmInlinedLambdaBoundValueClassNotUnboxed`]), for the lambdas common
//! lowering expanded itself. The byte splice converts its own at the `invoke` it replaces.

use krusty::ir::{
    Callee, ExprId, IrDebugLocalProvenance, IrExpr, IrFile, IrTypeOp, ValueClassAdapter,
};
use krusty::kotlin_version::Quirk;
use krusty::types::{Ty, TypeName};

use super::boxing_rewrites::box_wrap;
use super::Under;

/// An inlined lambda parameter's declaration and the value class bounding its type.
pub(super) struct BoundParameter {
    declaration: ExprId,
    value_class: TypeName,
}

/// The affected parameters, read while their declarations still name the type parameter.
pub(super) fn collect(ir: &IrFile, under: &Under) -> Vec<BoundParameter> {
    if !ir
        .reference
        .has(Quirk::JvmInlinedLambdaBoundValueClassNotUnboxed)
    {
        return Vec::new();
    }
    ir.exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expression)| {
            let declaration = id as ExprId;
            let IrExpr::Variable {
                ty, init: Some(_), ..
            } = expression
            else {
                return None;
            };
            if ty.is_nullable() || !ty.is_ty_param() {
                return None;
            }
            // A receiver crosses `invoke` like any other parameter (`run`, `with`, `apply`).
            if !matches!(
                ir.debug_local_provenance(declaration),
                Some(
                    IrDebugLocalProvenance::InlineLambdaParameter { .. }
                        | IrDebugLocalProvenance::InlineLambdaReceiver { .. }
                )
            ) {
                return None;
            }
            let occurrence = super::member_names::value_class_bound_occurrence(*ty, under);
            let value_class = occurrence.obj_internal()?;
            (!occurrence.is_nullable() && under.contains_key(&value_class)).then_some(
                BoundParameter {
                    declaration,
                    value_class,
                },
            )
        })
        .collect()
}

/// Hand each parameter the `invoke` argument, the box, converted straight to the carrier: a cast
/// the box fails.
pub(super) fn realize(ir: &mut IrFile, parameters: Vec<BoundParameter>, under: &Under) {
    for BoundParameter {
        declaration,
        value_class,
    } in parameters
    {
        let IrExpr::Variable {
            init: Some(value), ..
        } = ir.exprs[declaration as usize]
        else {
            continue;
        };
        let boxed = match unboxed_operand(ir, value) {
            Some(boxed) => without_casts_to(ir, boxed, value_class),
            None => {
                box_wrap(ir, value, value_class);
                value
            }
        };
        let argument = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            boxed,
            Ty::nullable(Ty::obj("kotlin/Any")),
        ));
        let carrier = super::erase(&Ty::obj_name(value_class), under);
        let converted = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            carrier,
        ));
        if let IrExpr::Variable { init, .. } = &mut ir.exprs[declaration as usize] {
            *init = Some(converted);
        }
    }
}

/// The box `value` takes the carrier out of, where it does.
fn unboxed_operand(ir: &IrFile, value: ExprId) -> Option<ExprId> {
    match &ir.exprs[value as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => unboxed_operand(ir, *arg),
        IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } if matches!(
            **callee,
            Callee::ValueClassAdapter {
                adapter: ValueClassAdapter::Unbox,
                ..
            }
        ) =>
        {
            dispatch_receiver.or_else(|| args.first().copied())
        }
        _ => None,
    }
}

/// `value` below the casts that only name the class of the box for the `unbox-impl` no longer made.
fn without_casts_to(ir: &IrFile, value: ExprId, value_class: TypeName) -> ExprId {
    match &ir.exprs[value as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::Cast | IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if type_operand.non_null().obj_internal() == Some(value_class) => {
            without_casts_to(ir, *arg, value_class)
        }
        _ => value,
    }
}
