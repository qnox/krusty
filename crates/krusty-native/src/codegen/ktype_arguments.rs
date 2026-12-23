//! `KType.arguments` on a target that stores a type's arguments as variance codes and types.
//!
//! A `typeOf` object keeps its arguments in two parallel arrays, the encoding the stdlib's own
//! `KTypeProjectionList(IntArray, Array<KType?>)` reads, so a read of `arguments` is that
//! constructor applied to the two arrays the runtime reads off the receiver. The rewrite runs in
//! the common preparation, ahead of the emission closure, so the dependency inventory roots the
//! constructor like any other a body calls. The receiver
//! is evaluated once, into a temporary.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::fx_hash::HashSet;
use krusty::ir::{
    Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrIntrinsic, IrKTypeArgumentsPart,
};
use krusty::types::Ty;

/// The calls this target realizes itself: `typeOf` as a companion read and `KType.arguments` as a
/// projection list built from the arrays of the receiver's `typeOf` object.
pub fn realize_target_calls(
    ir: &mut IrFile,
    facts: &TargetCallFacts<'_>,
) -> Result<(), krusty::backend::CommonIrPreparationError> {
    super::interop_type_of::realize(ir, facts)
        .and_then(|()| realize(ir, facts))
        .map_err(krusty::backend::CommonIrPreparationError::Invariant)
}

/// Replace each read of `KType.arguments` by the construction of the stdlib's projection list.
pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    if facts.ktype_arguments_targets.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::default();
    let mut next_slot: Option<u32> = None;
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
            // The receiver is evaluated once, into a temporary the two array reads share.
            let slot = *next_slot.get_or_insert_with(|| ir.next_value_slot());
            next_slot = Some(slot + 1);
            let receiver_ty = ir
                .checked_type(receiver)
                .unwrap_or_else(|| Ty::obj("kotlin/reflect/KType"));
            let declaration = ir.add_expr(IrExpr::Variable {
                index: slot,
                ty: receiver_ty,
                init: Some(receiver),
                named: false,
            });
            let variances = part(
                ir,
                slot,
                receiver_ty,
                IrKTypeArgumentsPart::Variances,
                Ty::obj("kotlin/IntArray"),
            );
            let types = part(
                ir,
                slot,
                receiver_ty,
                IrKTypeArgumentsPart::Types,
                Ty::array(Ty::nullable(Ty::obj("kotlin/reflect/KType"))),
            );
            let construction = ir.add_expr(IrExpr::New {
                internal: list.classifier,
                args: vec![variances, types],
                ctor_params: Some(list.parameters.clone()),
                declared_params: Some(list.parameters.clone().into_boxed_slice()),
                ctor_desc: None,
                external_target: Some(list.constructor),
                defaults: Box::new([]),
                default_prefix_count: 0,
            });
            ir.set_logical_type(construction, result);
            ir.exprs[expression as usize] = IrExpr::Block {
                stmts: vec![declaration],
                value: Some(construction),
            };
            ir.set_logical_type(expression, result);
        }
    }
    Ok(())
}

/// One array of the stored arguments of the temporary's `KType`.
fn part(ir: &mut IrFile, slot: u32, receiver_ty: Ty, part: IrKTypeArgumentsPart, ty: Ty) -> ExprId {
    let read = ir.add_expr(IrExpr::GetValue(slot));
    ir.set_logical_type(read, receiver_ty);
    let array = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Intrinsic {
            operation: IrIntrinsic::KTypeArguments { part },
            ret: ty,
        }),
        dispatch_receiver: Some(read),
        args: Vec::new(),
    });
    ir.set_logical_type(array, ty);
    array
}
