//! A property reference used as a `KProperty` value, realized as a function value.
//!
//! Common lowering keeps such a reference checked
//! ([`IrCheckedOperation::PropertyReference`]): it names the property, its bound receiver and the
//! function type the reference is a value of, and each target chooses the object it becomes. A
//! target whose every reference object is a function value calls [`realize`], which turns each
//! reference into one: an [`IrCallableReference`] whose adapter reads the property, marked
//! [`IrPropertyFunctionReference::reflective`] so the target also answers the reference's
//! reflective members (`get`, `name`) through it. Every other target leaves the checked node to
//! its own reference objects.
//!
//! The read is the checked operation a source read of the property is:
//! [`IrCheckedOperation::PropertyRead`] for a property of this file, through the receiver its
//! selection declares, and [`IrCheckedOperation::ExternalPropertyRead`] for a dependency one,
//! through its getter's checked target. A shape whose read the reference's one receiver cannot
//! supply, or whose getter each read splices, stays checked, and the target declines it by name.

use crate::fir::{
    FirCallableReferenceBinding, FirPropertyDispatch, FirPropertyReferenceTarget, FirPropertyTarget,
};
use crate::ir::{
    ExprId, IrCallableReference, IrCallableReferenceTarget, IrCheckedOperation,
    IrCheckedSubstitution, IrExpr, IrFile, IrFunction, IrLocalPropertyLayout, IrPropertyDispatch,
    IrPropertyFunctionReference, IrTypeOp,
};
use crate::types::{Ty, TyKind};

/// Realize every emitted `KProperty` reference of `ir` as a function value.
///
/// Only a reference some emitted body, default or enum argument structurally reaches is realized:
/// an orphan node, or one a retained inline template still holds, is never executed, so it gets no
/// adapter bodies and none of their dependency roots.
///
/// A delegated property's `KProperty` argument, the delegate's metadata, is one too: kotlinc hands
/// the delegate the same reference a source `::p` makes, so `get`, `set` and `name` answer through
/// it. Common lowering records its function type and exact `KPropertyN` like a source reference's.
///
/// A mutable reference gets its write adapter: another file of the program may write through it,
/// and a producer's unit cannot tell, so the writer cannot depend on this unit's own calls.
pub fn realize(ir: &mut IrFile) {
    let mut seen = crate::fx_hash::HashSet::default();
    let emitted: Vec<ExprId> = super::enums::emitted_use_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .filter(|&expression| seen.insert(expression))
        .collect();
    for id in emitted {
        let IrExpr::Checked(checked) = ir.expr(id) else {
            continue;
        };
        let IrCheckedOperation::PropertyReference {
            target,
            delegated,
            binding,
            dispatch_receiver,
            extension_receiver,
            mutable,
            substitutions,
            context_arguments,
            adaptation: None,
            function_type: Some(function_type),
            ..
        } = &**checked
        else {
            continue;
        };
        let contexts = context_arguments.clone();
        let bound = match (dispatch_receiver, extension_receiver) {
            (None, None) => None,
            (Some(receiver), None) => Some((*receiver, false)),
            (None, Some(receiver)) => Some((*receiver, true)),
            (Some(_), Some(_)) => continue,
        };
        let reference = Reference {
            target: target.clone(),
            delegated: *delegated,
            binding: *binding,
            bound,
            mutable: *mutable,
            contexts,
            substitutions: substitutions.clone(),
            function_type: *function_type,
        };
        if let Some(value) = function_value(ir, reference) {
            ir.exprs[id as usize] = value;
        }
    }
}

/// The checked facts of one reference site.
struct Reference {
    target: FirPropertyReferenceTarget,
    /// Whether this is a delegated property's metadata, the reference its delegate is handed.
    delegated: bool,
    binding: FirCallableReferenceBinding,
    /// The bound receiver, and whether it is the property's extension receiver.
    bound: Option<(ExprId, bool)>,
    mutable: bool,
    /// The context values the reference site binds, in declaration order. The adapters take them
    /// as their leading captured parameters.
    contexts: Vec<ExprId>,
    substitutions: Vec<IrCheckedSubstitution>,
    function_type: Ty,
}

/// How the reference's receivers reach the property, and the property's type.
struct ReadShape {
    /// The class instance a MEMBER extension property's accessor dispatches on, beside its
    /// extension receiver in `receiver`. An unbound reference takes it first, as `KProperty2.get`
    /// takes its operands; no reference binds it.
    dispatch: Option<Ty>,
    /// The receiver the reference supplies, at the reference's own type.
    receiver: Option<Ty>,
    /// The declaration's leading context parameters, which the reference site binds.
    contexts: Vec<Ty>,
    extension: bool,
    ty: Ty,
    /// The extension receiver and property type the declaration's accessors are compiled
    /// against, which a specialized reference's receiver crosses into and its result out of.
    declared: Option<(Option<Ty>, Ty)>,
}

/// The function value `reference` is, or `None` for a shape whose read its operands cannot
/// supply.
fn function_value(ir: &mut IrFile, reference: Reference) -> Option<IrExpr> {
    let TyKind::Fun(signature) = reference.function_type.non_null().kind() else {
        return None;
    };
    let mut shape = read_shape(ir, &reference.target, &reference.substitutions)?;
    // A delegated property's metadata names its declaration unspecialized, whose receivers are
    // the classifiers only; the checker recorded them at the types the property applies its owner
    // at (`A<T>` inside a generic class), and those are the adapter's parameters.
    if reference.delegated
        && matches!(reference.target, FirPropertyReferenceTarget::Module(_))
        && reference.binding == FirCallableReferenceBinding::Unbound
        && signature.params.len()
            == usize::from(shape.dispatch.is_some()) + usize::from(shape.receiver.is_some())
    {
        let mut recorded = signature.params.iter().copied();
        if shape.dispatch.is_some() {
            shape.dispatch = recorded.next();
        }
        if shape.receiver.is_some() {
            shape.receiver = recorded.next();
        }
    }
    if shape.contexts.len() != reference.contexts.len() {
        return None;
    }
    // The reference carries one receiver: bound, it is the adapter's capture; unbound, the
    // adapter's one parameter. A receiverless property takes neither. A member extension
    // property's two receivers are both the unbound adapter's parameters, the instance first.
    let unbound: Vec<Ty> = shape.dispatch.into_iter().chain(shape.receiver).collect();
    let captured = match (reference.binding, shape.receiver, reference.bound) {
        (FirCallableReferenceBinding::Unbound, Some(_), None)
            if signature.params.as_slice() == unbound.as_slice() =>
        {
            false
        }
        (_, None, None) if signature.params.is_empty() => false,
        (_, Some(_), Some((_, extension)))
            if shape.dispatch.is_none()
                && signature.params.is_empty()
                && extension == shape.extension =>
        {
            true
        }
        _ => return None,
    };
    let receivers = receivers(ir, &shape);
    let contexts = context_reads(ir, &shape);
    let read = read(ir, &reference, &shape, receivers, contexts)?;
    let body = ir.callable_reference_adapter_body(read, shape.ty, signature.ret);
    let mut params = shape.contexts.clone();
    if captured {
        params.extend(shape.receiver);
    }
    // The unbound receivers are the caller's arguments, at the types the function type names.
    params.extend(signature.params.iter().copied());
    let own_from = shape.contexts.len() as u32 + u32::from(captured);
    let adapter = add_adapter(ir, params, signature.ret, body, own_from);
    let writer = reference
        .mutable
        .then(|| writer(ir, &reference, &shape, captured))
        .flatten();
    Some(IrExpr::CallableReference(Box::new(IrCallableReference {
        target: IrCallableReferenceTarget::Property(Box::new(IrPropertyFunctionReference {
            target: reference.target,
            binding: reference.binding,
            bound_extension_receiver: reference.bound.is_some_and(|(_, extension)| extension),
            mutable: reference.mutable,
            reflective: true,
            writer,
            substitutions: reference.substitutions,
        })),
        adapter,
        captures: reference.contexts.clone(),
        bound_receiver: reference.bound.map(|(receiver, _)| receiver),
        bound_contexts: u32::try_from(reference.contexts.len())
            .expect("too many bound context arguments"),
        function_type: reference.function_type,
        declaration_parameters: shape
            .extension
            .then_some(shape.receiver)
            .flatten()
            .into_iter()
            .collect(),
        declaration_result: shape.ty,
        declaration_suspend: false,
        adaptation: None,
        adapter_input_types: Box::default(),
        reflection_owner: None,
        reflective_classifiers: None,
    })))
}

/// A private static adapter taking `params` and answering `ret` with `body`, whose first
/// `own_from` parameters are the reference's captures.
fn add_adapter(
    ir: &mut IrFile,
    params: Vec<Ty>,
    ret: Ty,
    body: ExprId,
    own_from: u32,
) -> crate::ir::FunId {
    let adapter = ir.add_fun(IrFunction {
        name: format!("$property_ref_{}", ir.functions.len()),
        params,
        ret: crate::types::stored_value_ty(ret),
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.set_method_visibility(adapter, crate::types::Visibility::Private);
    ir.lambda_own_params_from.insert(adapter, own_from);
    adapter
}

/// The adapter writing the property of a mutable reference: it takes the receiver operand in the
/// read adapter's slot, captured or not, then the written value, and answers `Unit`. A dependency
/// property is written through the setter its reference selected, as a source write of it is.
/// `None` for a reference without a write it can name.
fn writer(
    ir: &mut IrFile,
    reference: &Reference,
    shape: &ReadShape,
    captured: bool,
) -> Option<crate::ir::FunId> {
    let receivers = receivers(ir, shape);
    let contexts = context_reads(ir, shape);
    let slot = (shape.contexts.len()
        + usize::from(shape.dispatch.is_some())
        + usize::from(shape.receiver.is_some())) as u32;
    let mut value = ir.add_expr(IrExpr::GetValue(slot));
    // The reference is called through the erased `KMutableProperty.set(Any?)`, so the written value
    // reaches this adapter unchecked. Kotlin/Wasm's own bridge casts it to the declared parameter
    // type before the setter body runs: a value of another class fails here, before the write.
    if shape.ty.obj_internal().is_some() {
        value = ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, value, shape.ty));
    }
    let declared = shape.declared.map_or(shape.ty, |(_, declared)| declared);
    if declared != shape.ty {
        value = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, declared));
    }
    let write = match &reference.target {
        FirPropertyReferenceTarget::Module(property) => IrCheckedOperation::PropertyWrite {
            target: *property,
            dispatch_receiver: receivers.dispatch,
            extension_receiver: receivers.extension,
            context_arguments: contexts,
            value,
            substitutions: Vec::new(),
        },
        FirPropertyReferenceTarget::SpecializedModule { property, .. } => {
            IrCheckedOperation::PropertyWrite {
                target: *property,
                dispatch_receiver: receivers.dispatch,
                extension_receiver: receivers.extension,
                context_arguments: contexts,
                value,
                substitutions: reference.substitutions.clone(),
            }
        }
        FirPropertyReferenceTarget::External {
            setter: Some(setter),
            setter_substitutions,
            ..
        } => {
            let FirPropertyTarget::External {
                property,
                receiver,
                parameters,
                result,
                dispatch,
                ..
            } = setter.as_ref()
            else {
                unreachable!("a dependency property reference's setter is an external accessor");
            };
            IrCheckedOperation::ExternalPropertyWrite {
                target: *property,
                dispatch: property_dispatch(dispatch),
                receiver: receivers.dispatch.or(receivers.extension),
                arguments: vec![value],
                parameters: parameters.iter().map(|parameter| parameter.get()).collect(),
                result: result.get(),
                substitutions: crate::ir::IrCheckedSubstitution::lower(setter_substitutions),
                source_receiver: receivers
                    .dispatch
                    .and(*receiver)
                    .map(|receiver| receiver.get()),
            }
        }
        _ => return None,
    };
    let write = ir.add_expr(IrExpr::Checked(Box::new(write)));
    // As a read does, the write records the type a source write's producer does.
    ir.set_logical_type(write, Ty::Unit);
    let body = ir.callable_reference_adapter_body(write, Ty::Unit, Ty::Unit);
    let params = shape
        .contexts
        .iter()
        .copied()
        .chain(shape.dispatch)
        .chain(shape.receiver)
        .chain([shape.ty])
        .collect();
    let own_from = shape.contexts.len() as u32 + u32::from(captured);
    Some(add_adapter(ir, params, Ty::Unit, body, own_from))
}

/// The declared context parameter types of a specialized property, which a reference without
/// type arguments binds as they are declared. A substituted context type is not realized.
fn specialized_contexts(
    ir: &IrFile,
    property: crate::ir::PropertyId,
    substitutions: &[IrCheckedSubstitution],
) -> Option<Vec<Ty>> {
    let declared = match ir.local_property_layouts.get(&property) {
        Some(
            IrLocalPropertyLayout::TopLevelAccessor {
                context_parameters, ..
            }
            | IrLocalPropertyLayout::Member {
                context_parameters, ..
            },
        ) => context_parameters.clone(),
        _ => Vec::new(),
    };
    (declared.is_empty() || substitutions.is_empty()).then_some(declared)
}

/// The adapter's context operands: its leading captured parameters, in declaration order.
fn context_reads(ir: &mut IrFile, shape: &ReadShape) -> Vec<ExprId> {
    (0..shape.contexts.len() as u32)
        .map(|slot| ir.add_expr(IrExpr::GetValue(slot)))
        .collect()
}

/// The adapter's receiver operands, the parameters after the contexts, in the slots an access
/// takes them in: a member extension property's class instance, then its extension receiver.
fn receivers(ir: &mut IrFile, shape: &ReadShape) -> Receivers {
    let first = shape.contexts.len() as u32;
    let dispatch = shape.dispatch.map(|_| ir.add_expr(IrExpr::GetValue(first)));
    let slot = first + u32::from(dispatch.is_some());
    let operand = shape.receiver.map(|receiver| {
        let value = ir.add_expr(IrExpr::GetValue(slot));
        match shape.declared {
            Some((Some(declared), _)) if shape.extension && declared != receiver => {
                ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, declared))
            }
            _ => value,
        }
    });
    if shape.extension {
        Receivers {
            dispatch,
            extension: operand,
        }
    } else {
        Receivers {
            dispatch: operand,
            extension: None,
        }
    }
}

/// The receiver a read of `target` takes, and the property's type. `None` for a property whose
/// read wants another operand than one receiver, or whose getter each read splices.
fn read_shape(
    ir: &IrFile,
    target: &FirPropertyReferenceTarget,
    substitutions: &[IrCheckedSubstitution],
) -> Option<ReadShape> {
    match target {
        FirPropertyReferenceTarget::Module(property) => {
            let ty = ir.checked_properties.get(property)?.ty;
            let (receiver, extension, contexts) = match ir.local_property_layouts.get(property)? {
                IrLocalPropertyLayout::TopLevelStorage {
                    qualifier: None, ..
                } => (None, false, Vec::new()),
                IrLocalPropertyLayout::TopLevelAccessor {
                    receiver,
                    context_parameters,
                    ..
                } => (*receiver, receiver.is_some(), context_parameters.clone()),
                IrLocalPropertyLayout::Member {
                    owner,
                    context_parameters,
                    ..
                } => (
                    Some(Ty::obj_name(*owner)),
                    false,
                    context_parameters.clone(),
                ),
                IrLocalPropertyLayout::MemberExtension {
                    owner,
                    receiver,
                    context_parameters,
                    ..
                } => {
                    return Some(ReadShape {
                        dispatch: Some(Ty::obj_name(*owner)),
                        receiver: Some(*receiver),
                        contexts: context_parameters.clone(),
                        extension: true,
                        ty,
                        declared: None,
                    })
                }
                _ => return None,
            };
            Some(ReadShape {
                dispatch: None,
                receiver,
                contexts,
                extension,
                ty,
                declared: None,
            })
        }
        FirPropertyReferenceTarget::SpecializedModule {
            property,
            receiver,
            extension_receiver,
            property_type,
            declared_receiver,
            declared_property_type,
            getter_inline_splice: None,
            ..
        } => Some(ReadShape {
            dispatch: None,
            receiver: receiver.map(|receiver| receiver.get()),
            contexts: specialized_contexts(ir, *property, substitutions)?,
            extension: *extension_receiver,
            ty: property_type.get(),
            declared: Some((
                declared_receiver.map(|receiver| receiver.get()),
                declared_property_type.get(),
            )),
        }),
        FirPropertyReferenceTarget::External {
            getter,
            extension_receiver,
            property_type,
            ..
        } => {
            let FirPropertyTarget::External {
                receiver,
                parameters,
                extension_receiver_parameter: None,
                ..
            } = getter.as_ref()
            else {
                return None;
            };
            parameters.is_empty().then(|| ReadShape {
                dispatch: None,
                receiver: receiver.map(|receiver| receiver.get()),
                contexts: Vec::new(),
                extension: *extension_receiver,
                ty: property_type.get(),
                declared: None,
            })
        }
        FirPropertyReferenceTarget::Emitted {
            reflection_owner,
            property_type,
            ..
        } => Some(ReadShape {
            dispatch: None,
            receiver: reflection_owner.as_ref().map(|owner| owner.get()),
            contexts: Vec::new(),
            extension: false,
            ty: property_type.get(),
            declared: None,
        }),
        FirPropertyReferenceTarget::SpecializedModule { .. }
        | FirPropertyReferenceTarget::Classifier { .. } => None,
    }
}

/// The adapter's receiver operand, in the slot an access takes it in.
struct Receivers {
    dispatch: Option<ExprId>,
    extension: Option<ExprId>,
}

/// The checked read of the referenced property through the adapter's receiver operand, at the
/// property type the reference reads.
fn read(
    ir: &mut IrFile,
    reference: &Reference,
    shape: &ReadShape,
    receivers: Receivers,
    contexts: Vec<ExprId>,
) -> Option<ExprId> {
    let module = match &reference.target {
        FirPropertyReferenceTarget::Module(property) => Some((*property, Vec::new())),
        FirPropertyReferenceTarget::SpecializedModule { property, .. } => {
            Some((*property, reference.substitutions.clone()))
        }
        _ => None,
    };
    if let Some((property, substitutions)) = module {
        // An object's property is static storage qualified by the object: its read names that
        // singleton, whichever value the reference captured as its receiver.
        let dispatch_receiver = match ir.local_property_layouts.get(&property) {
            Some(IrLocalPropertyLayout::TopLevelStorage {
                qualifier: Some(classifier),
                ..
            }) if receivers.dispatch.is_some() => {
                let classifier = *classifier;
                Some(ir.add_expr(IrExpr::SingletonValue { classifier }))
            }
            _ => receivers.dispatch,
        };
        let read = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::PropertyRead {
                target: property,
                dispatch_receiver,
                extension_receiver: receivers.extension,
                context_arguments: contexts,
                substitutions,
            },
        )));
        // A module read names no type of its own; its producer records the declared one, as
        // every source read's does.
        let declared = shape.declared.map_or(shape.ty, |(_, declared)| declared);
        ir.set_logical_type(read, declared);
        return Some(if declared == shape.ty {
            read
        } else {
            ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, read, shape.ty))
        });
    }
    if let FirPropertyReferenceTarget::Emitted { getter, .. } = &reference.target {
        // The emitted getter, called on the instance the adapter's receiver operand names.
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(crate::ir::Callee::local(*getter)),
            dispatch_receiver: receivers.dispatch,
            args: Vec::new(),
        });
        ir.set_logical_type(call, shape.ty);
        return Some(call);
    }
    let FirPropertyReferenceTarget::External { getter, .. } = &reference.target else {
        return None;
    };
    let FirPropertyTarget::External {
        property,
        receiver,
        parameters,
        result,
        dispatch,
        ..
    } = getter.as_ref()
    else {
        return None;
    };
    Some(
        ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::ExternalPropertyRead {
                target: *property,
                dispatch: property_dispatch(dispatch),
                receiver: receivers.dispatch.or(receivers.extension),
                arguments: Vec::new(),
                parameters: parameters.iter().map(|parameter| parameter.get()).collect(),
                result: result.get(),
                substitutions: reference.substitutions.clone(),
                source_receiver: receivers
                    .dispatch
                    .and(*receiver)
                    .map(|receiver| receiver.get()),
            },
        ))),
    )
}

/// The dispatch an external accessor call makes, as the reference's selected accessor records it.
fn property_dispatch(dispatch: &FirPropertyDispatch) -> IrPropertyDispatch {
    match dispatch {
        FirPropertyDispatch::Ordinary => IrPropertyDispatch::Ordinary,
        FirPropertyDispatch::Super {
            owner, interface, ..
        } => IrPropertyDispatch::Super {
            owner: *owner,
            interface: *interface,
        },
    }
}
