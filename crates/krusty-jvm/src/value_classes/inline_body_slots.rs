//! The slot types a lambda's retained inline body is lowered against.
//!
//! A lambda's implementation method receives its own value-class parameters boxed through the
//! `Object` slots of `FunctionN.invoke`. Its retained inline body does not cross that boundary: like
//! the lambda kotlinc inlines, it takes each parameter unboxed, and whoever inlines it unboxes the
//! incoming box once at the `invoke` (`StackValue.coerce`). The inline body can also declare slots
//! the implementation does not, such as the result of the frame a local `return` leaves; a store
//! into one is a representation boundary like any other.

use crate::shared_captures::holder_class;
use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::types::Ty;

/// The declared types of the slots each retained inline body reads and writes: each lambda's own
/// parameters, by the slot its bodies read them from, and the locals each template declares, by the
/// template's root.
pub(super) struct DeclaredSlots {
    own_parameters: HashMap<u32, Vec<(u32, Ty)>>,
    template_locals: HashMap<ExprId, Vec<(u32, Ty)>>,
}

/// Read before value-class lowering boxes the implementations' parameters and erases the
/// declarations.
pub(super) fn declared_slots(ir: &IrFile, under: &super::Under) -> DeclaredSlots {
    let template_locals = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Lambda {
                inline_body: Some(inline_body),
                ..
            } => Some((*inline_body, locals_declared_in(ir, *inline_body, under))),
            _ => None,
        })
        .collect();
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
    DeclaredSlots {
        own_parameters: parameters,
        template_locals,
    }
}

fn locals_declared_in(ir: &IrFile, template: ExprId, under: &super::Under) -> Vec<(u32, Ty)> {
    let mut reachable = HashSet::default();
    super::body_scopes::collect_reachable_scoped(&ir.exprs, template, &mut reachable);
    reachable
        .into_iter()
        .filter_map(|id| match &ir.exprs[id as usize] {
            IrExpr::Variable { index, ty, .. } => {
                Some((*index, erased_type_parameter_slot_ty(ir, id, *ty, under)))
            }
            _ => None,
        })
        .collect()
}

impl DeclaredSlots {
    /// The slot types of `template`, the inline body of the lambda `function`: the
    /// implementation's `slots`, with the lambda's own parameters as it declares them and the
    /// template's own locals.
    pub(super) fn of_template(
        &self,
        function: u32,
        template: ExprId,
        mut slots: HashMap<u32, Ty>,
    ) -> HashMap<u32, Ty> {
        let own = self.own_parameters.get(&function).into_iter().flatten();
        let locals = self.template_locals.get(&template).into_iter().flatten();
        slots.extend(own.chain(locals).copied());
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

/// A local declared without an initializer keeps its declaration's type beside the type of the
/// variable node, and a value class there erases as it does on the node, or the slot would hold the
/// box of a value that is stored as its carrier. A class capturing a `var` keeps the holder's
/// element type beside its field: it erases where that changes the holder, or the class would
/// expect another one than its caller makes. An `ObjectRef` keeps the declared element, which its
/// generic signature names.
pub(super) fn erase_side_table_slots(ir: &mut IrFile, under: &super::Under) {
    for declared in ir.deferred_local_types.values_mut() {
        *declared = super::erase(declared, under);
    }
    let captured = ir
        .shared_class_capture_fields
        .values_mut()
        .chain(ir.shared_super_capture_parameters.values_mut())
        .chain(ir.shared_secondary_super_capture_parameters.values_mut());
    for element in captured {
        let carrier = super::erase(element, under);
        if holder_class(&carrier).0 != holder_class(element).0 {
            *element = carrier;
        }
    }
}
