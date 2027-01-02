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
use krusty::types::{Ty, TypeName};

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

/// Pre-erasure slot adjustments collected before step-3 erasure mutates `ir.exprs`: the
/// boxed slot types for inline type-parameter variables and the constructed results of inline
/// type-parameter frames.
pub(super) struct PreparedSlots {
    frame_results: HashMap<ExprId, Vec<ExprId>>,
    boxed_vars: HashMap<ExprId, Ty>,
}

/// Prepares inline type-parameter slot and frame-result facts before step-3 erasure mutates
/// `ir.exprs`, and erases side-table slot declarations.
pub(super) fn prepare(ir: &mut IrFile, under: &super::Under) -> PreparedSlots {
    let frame_results = type_parameter_frame_results(ir, under);
    let boxed_vars = erased_type_parameter_boxes(ir, under);
    erase_side_table_slots(ir, under);
    PreparedSlots {
        frame_results,
        boxed_vars,
    }
}

impl PreparedSlots {
    /// Returns the erased slot type for variable expression `id`, keeping boxed inline
    /// type-parameter variables boxed when their nullable form is boxed.
    pub(super) fn erased_variable_ty(&self, id: ExprId, ty: &Ty, under: &super::Under) -> Ty {
        self.boxed_vars
            .get(&id)
            .copied()
            .unwrap_or_else(|| super::erase(ty, under))
    }

    /// Boxes the constructed value-class results of an expanded inline type-parameter frame `id`
    /// where each producer is still unboxed.
    pub(super) fn record_frame_result_box(
        &self,
        ops: &mut Vec<(ExprId, super::BoxOp)>,
        repr_ctx: &super::ReprCtx<'_>,
        id: ExprId,
    ) {
        for &made in self.frame_results.get(&id).into_iter().flatten() {
            if let super::Repr::Unboxed(x) = repr_ctx.repr(made) {
                ops.push((made, repr_ctx.box_op(made, x)));
            }
        }
    }
}

/// Pre-erasure boxed slot types for inline type-parameter variables before step-3 erasure mutates
/// `ir.exprs`.
fn erased_type_parameter_boxes(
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

/// Each expanded inline body whose result is declared as a type parameter erased to a reference and
/// is, on every path, a value class constructed there or `null`, with those constructions. kotlinc
/// boxes each where it is made: this records on the body that its result is the box, so whoever
/// takes it unboxes, and returns the constructions to box. Any other producer may hold the box
/// already, so a body with one is left as it is.
fn type_parameter_frame_results(
    ir: &mut IrFile,
    under: &super::Under,
) -> HashMap<ExprId, Vec<ExprId>> {
    let results = (0..ir.exprs.len() as ExprId)
        .filter_map(|frame| {
            let value = type_parameter_result(ir, under, frame)?;
            let mut made = Vec::new();
            let classifier =
                constructed_results(ir, under, value, &mut made)?.then_some(made.first()?.1)?;
            made.iter()
                .all(|&(_, other)| other == classifier)
                .then_some((frame, made, classifier))
        })
        .collect::<Vec<_>>();
    results
        .into_iter()
        .map(|(frame, made, classifier)| {
            ir.set_physical_type(frame, Ty::obj_name(classifier));
            (
                frame,
                made.into_iter().filter_map(|(made, _)| made).collect(),
            )
        })
        .collect()
}

/// The value of `frame`, when it is an expanded inline body declared to return a type parameter
/// erased to a reference.
fn type_parameter_result(ir: &IrFile, under: &super::Under, frame: ExprId) -> Option<ExprId> {
    let declared = ir.inline_declared_type(frame)?;
    if !ir.is_inline_result_boundary(frame)
        || !declared.non_null().is_ty_param()
        || !super::is_ref(&super::erase(&declared, under))
    {
        return None;
    }
    match ir.exprs[frame as usize] {
        IrExpr::Block { value, .. } => value,
        _ => None,
    }
}

/// Collect into `made` the value classes constructed as `value`, through trailing blocks and
/// branches. `Some(false)` or `None` when some path yields anything else: a construction is boxed
/// where it is made, inside any block that declares locals, and the emitter writes the box after a
/// spliced lambda's locals end.
fn constructed_results(
    ir: &IrFile,
    under: &super::Under,
    value: ExprId,
    made: &mut Vec<(Option<ExprId>, TypeName)>,
) -> Option<bool> {
    Some(match &ir.exprs[value as usize] {
        IrExpr::Block {
            value: Some(inner), ..
        } => {
            if type_parameter_result(ir, under, value).is_some() {
                // A nested body of this kind boxes its own result, so it only says of which class.
                let mut nested = Vec::new();
                let boxed = constructed_results(ir, under, *inner, &mut nested)?;
                made.extend(nested.into_iter().map(|(_, classifier)| (None, classifier)));
                boxed
            } else {
                constructed_results(ir, under, *inner, made)?
            }
        }
        IrExpr::When { branches, .. } => {
            // A conditional whose own result is a value class joins on its carrier, so the value
            // joined is what is boxed; one that joins at the type parameter is boxed per branch.
            let joined = ir
                .whens
                .exhaustive
                .get(&value)
                .copied()
                .or_else(|| ir.logical_type(value));
            if let Some(classifier) = joined
                .filter(|result| !result.is_nullable())
                .and_then(|result| result.obj_internal())
                .filter(|classifier| under.contains_key(classifier))
            {
                made.push((Some(value), classifier));
                return Some(true);
            }
            for &(_, branch) in branches {
                if !constructed_results(ir, under, branch, made)? {
                    return Some(false);
                }
            }
            true
        }
        IrExpr::New { internal, .. } if under.contains_key(internal) => {
            made.push((Some(value), *internal));
            true
        }
        IrExpr::Const(krusty::ir::IrConst::Null) | IrExpr::Throw { .. } => true,
        // A branch joins the others at the type parameter, which does not change what it made.
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if type_operand.non_null().is_ty_param() => constructed_results(ir, under, *arg, made)?,
        _ => false,
    })
}

/// A local declared without an initializer keeps its declaration's type beside the type of the
/// variable node, and a value class there erases as it does on the node, or the slot would hold the
/// box of a value that is stored as its carrier. A class capturing a `var` keeps the holder's
/// element type beside its field: it erases where that changes the holder, or the class would
/// expect another one than its caller makes. An `ObjectRef` keeps the declared element, which its
/// generic signature names.
fn erase_side_table_slots(ir: &mut IrFile, under: &super::Under) {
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
