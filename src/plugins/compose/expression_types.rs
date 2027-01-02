//! The types of the expressions a composable function type reaches.
//!
//! kotlinc's transform retypes every composable function type in the bodies it lowers, written or
//! inferred, to the function type taking the composer and the change flags: a `vararg` of composable
//! function values is an array of that type, and a value read out of a `List<@Composable () -> Unit>`
//! is cast to it. Declarations keep the source type their metadata describes, so only what an
//! expression records changes here.

use super::runtime;
use crate::ir::{IrExpr, IrFile};
use crate::types::{FnAnnotationSite, FnSig, Ty, TyKind, TypeName};

/// Retype every expression type, cast target, local and array element that names a composable
/// function type the transform implements the calling convention of.
pub(super) fn retype(ir: &mut IrFile, composable: TypeName) {
    ir.rewrite_types(|ty| retyped(ty, composable));
    for expression in &mut ir.exprs {
        match expression {
            IrExpr::TypeOp { type_operand, .. } => {
                *type_operand = retyped(*type_operand, composable)
            }
            IrExpr::Variable { ty, .. } | IrExpr::AbsentArgument { ty, .. } => {
                *ty = retyped(*ty, composable)
            }
            IrExpr::Vararg { array_type, .. } | IrExpr::NewArray { array_type, .. } => {
                *array_type = retyped(*array_type, composable)
            }
            _ => {}
        }
    }
}

fn retyped(ty: Ty, composable: TypeName) -> Ty {
    match ty.kind() {
        TyKind::Fun(signature) => {
            let components = signature.with_components(
                signature
                    .params
                    .iter()
                    .map(|&parameter| retyped(parameter, composable))
                    .collect(),
                retyped(signature.ret, composable),
            );
            match components.kind() {
                TyKind::Fun(signature) if composable_signature(signature, composable) => {
                    runtime::composable_function_of(signature)
                }
                _ => components,
            }
        }
        TyKind::Obj(classifier, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .map(|&argument| retyped(argument, composable))
                .collect::<Vec<_>>(),
        ),
        TyKind::Nullable(inner) => Ty::nullable(retyped(inner, composable)),
        TyKind::OutProjection(inner) => Ty::out_projection(retyped(inner, composable)),
        TyKind::InProjection(inner) => Ty::in_projection(retyped(inner, composable)),
        _ => ty,
    }
}

/// A composable function type the transform implements the calling convention of: the one
/// annotation, no context receivers, not `suspend`, a unit result and fewer than ten parameters.
fn composable_signature(signature: &FnSig, composable: TypeName) -> bool {
    matches!(
        signature.annotations.as_slice(),
        [annotation] if annotation.site == FnAnnotationSite::Type
            && annotation.annotation == composable
    ) && signature.context_count == 0
        && !signature.suspend
        && signature.params.len() < super::restart_groups::SLOTS_PER_INT
        && matches!(signature.ret.kind(), TyKind::Unit)
}
