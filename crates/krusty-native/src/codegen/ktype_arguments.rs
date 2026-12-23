//! `KType.arguments` on a target that stores a type's arguments as variance codes and types.
//!
//! A `typeOf` object keeps its arguments in two parallel arrays, the encoding the stdlib's own
//! `KTypeProjectionList(IntArray, Array<KType?>)` reads, so a read of `arguments` is that
//! constructor applied to the two arrays the runtime reads off the receiver. The rewrite runs in
//! the common preparation, ahead of the emission closure, so the dependency inventory roots the
//! constructor like any other a body calls. The receiver is read once for each array, so it must
//! be one that reads the same twice.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::fx_hash::HashSet;
use krusty::ir::{
    Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrIntrinsic, IrKTypeArgumentsPart,
};
use krusty::types::Ty;

/// Replace each read of `KType.arguments` by the construction of the stdlib's projection list.
pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    if facts.ktype_arguments_targets.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::default();
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    for root in roots {
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Checked(operation) = ir.expr(expression) else {
                continue;
            };
            let IrCheckedOperation::ExternalPropertyRead {
                target,
                receiver: Some(receiver),
                result,
                ..
            } = &**operation
            else {
                continue;
            };
            if !facts.ktype_arguments_targets.contains(target) {
                continue;
            }
            let (receiver, result) = (*receiver, *result);
            let Some(list) = facts.projection_list else {
                return Err(
                    "`KType.arguments` needs the stdlib's `KTypeProjectionList`, which this \
                     library does not declare"
                        .into(),
                );
            };
            if !reads_the_same_twice(ir, receiver) {
                return Err(
                    "`KType.arguments` of a receiver that is not a local value or a `typeOf`"
                        .into(),
                );
            }
            let variances = part(ir, receiver, IrKTypeArgumentsPart::Variances, Ty::obj("kotlin/IntArray"));
            let types = part(
                ir,
                receiver,
                IrKTypeArgumentsPart::Types,
                Ty::array(Ty::nullable(Ty::obj("kotlin/reflect/KType"))),
            );
            ir.exprs[expression as usize] = IrExpr::New {
                internal: list.classifier,
                args: vec![variances, types],
                ctor_params: Some(list.parameters.clone()),
                declared_params: Some(list.parameters.clone().into_boxed_slice()),
                ctor_desc: None,
                external_target: Some(list.constructor),
                defaults: Box::new([]),
                default_prefix_count: 0,
            };
            ir.set_logical_type(expression, result);
        }
    }
    Ok(())
}

/// Whether evaluating `receiver` again yields the same value without any effect: a local value or
/// a `typeOf` of a fixed type.
fn reads_the_same_twice(ir: &IrFile, receiver: ExprId) -> bool {
    match ir.expr(receiver) {
        IrExpr::GetValue(_) => true,
        IrExpr::Call { callee, args, .. } => {
            args.is_empty()
                && matches!(
                    &**callee,
                    Callee::Intrinsic {
                        operation: IrIntrinsic::TypeOf { .. },
                        ..
                    }
                )
        }
        _ => false,
    }
}

/// One array of the receiver's stored arguments, with its own copy of the receiver read.
fn part(ir: &mut IrFile, receiver: ExprId, part: IrKTypeArgumentsPart, ty: Ty) -> ExprId {
    let copy = ir.expr(receiver).clone();
    let copy = ir.add_expr(copy);
    if let Some(receiver_ty) = ir.checked_type(receiver) {
        ir.set_logical_type(copy, receiver_ty);
    }
    let read = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Intrinsic {
            operation: IrIntrinsic::KTypeArguments { part },
            ret: ty,
        }),
        dispatch_receiver: Some(copy),
        args: Vec::new(),
    });
    ir.set_logical_type(read, ty);
    read
}
