//! The slot types a lambda's retained inline body is lowered against.
//!
//! A lambda's implementation method receives its own value-class parameters boxed through the
//! `Object` slots of `FunctionN.invoke`. Its retained inline body does not cross that boundary: like
//! the lambda kotlinc inlines, it takes each parameter unboxed, and whoever inlines it unboxes the
//! incoming box once at the `invoke` (`StackValue.coerce`).

use krusty::fx_hash::HashMap;

use krusty::ir::IrFile;
use krusty::types::Ty;

/// Each lambda's own parameters as the lambda declares them, by the slot its bodies read them from.
pub(super) struct OwnParameters(HashMap<u32, Vec<(u32, Ty)>>);

/// The declared types of every lambda's own parameters, read before value-class lowering boxes the
/// implementation's.
pub(super) fn own_parameters(ir: &IrFile) -> OwnParameters {
    let parameters = ir
        .lambda_own_params_from
        .iter()
        .map(|(&function, &own_from)| {
            let declaration = &ir.functions[function as usize];
            let base = u32::from(declaration.dispatch_receiver.is_some() && !declaration.is_static);
            let own = declaration
                .params
                .iter()
                .enumerate()
                .skip(own_from as usize)
                .map(|(index, &ty)| (base + index as u32, ty))
                .collect();
            (function, own)
        })
        .collect();
    OwnParameters(parameters)
}

impl OwnParameters {
    /// `slots`, the slot types of the lambda `function`'s implementation, with its own parameters
    /// as the lambda declares them.
    pub(super) fn unboxed(&self, function: u32, mut slots: HashMap<u32, Ty>) -> HashMap<u32, Ty> {
        for &(slot, ty) in self.0.get(&function).into_iter().flatten() {
            slots.insert(slot, ty);
        }
        slots
    }
}

/// An inline type-parameter variable whose erased JVM bound is a reference holds a value class
/// boxed when the nullable form of that value class keeps its box.
pub(super) fn erased_type_parameter_slot_ty(
    ir: &IrFile,
    declaration: krusty::ir::ExprId,
    ty: Ty,
    under: &super::Under,
) -> Ty {
    let Some(declared) = ir.inline_declared_type(declaration) else {
        return ty;
    };
    if !declared.non_null().is_ty_param() || !super::is_ref(&super::erase(&declared, under)) {
        return ty;
    }
    if ty.is_nullable() {
        return ty;
    }
    let Some(classifier) = ty.non_null().obj_internal() else {
        return ty;
    };
    if under.contains_key(&classifier) && super::nullable_is_boxed(classifier, under) {
        Ty::nullable(Ty::obj_name(classifier))
    } else {
        ty
    }
}

/// Pre-erasure boxed slot types for inline type-parameter variables before step-3 erasure mutates
/// `ir.exprs`.
pub(super) fn erased_type_parameter_boxes(
    ir: &IrFile,
    under: &super::Under,
) -> HashMap<krusty::ir::ExprId, Ty> {
    ir.exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expr)| {
            let krusty::ir::IrExpr::Variable { ty, .. } = expr else {
                return None;
            };
            let id = id as krusty::ir::ExprId;
            let boxed = erased_type_parameter_slot_ty(ir, id, *ty, under);
            (boxed != *ty).then_some((id, boxed))
        })
        .collect()
}
