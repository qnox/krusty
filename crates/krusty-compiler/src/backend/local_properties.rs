//! Exact realization of checked accesses to properties declared in the current source module.
//!
//! Pass 2 has already selected a stable [`PropertyId`]. This module joins that identity to the
//! declaration layout produced in common IR. It performs no name lookup and makes no target ABI
//! choice: member accesses remain semantic [`IrExpr::PropertyRead`] / [`IrExpr::PropertyWrite`]
//! nodes for the selected backend to realize.

use super::class_tables::{member_property_access, AccessorRole, MemberPropertyAccess};
use crate::fir::PropertyId;
use crate::ir::{
    Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrLocalPropertyLayout, IrVirtualTarget,
};
use crate::types::{Ty, TypeName};

/// A same-file call to a property accessor. A `companion { … }` block property's accessor is a
/// static member of the class whose block declared it, as common lowering placed it.
fn accessor_callee(ir: &IrFile, accessor: crate::ir::FunId) -> Callee {
    match ir.companion_blocks.declaring_class(accessor) {
        Some(class) => Callee::ClassStatic {
            owner: ir.classes[class as usize].fq_name_id(),
            function: accessor,
        },
        None => Callee::local(accessor),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RealizedLocalPropertyAccess {
    pub operation: ExprId,
    pub target: PropertyId,
    pub read: bool,
    pub direct_member: bool,
}

struct CheckedPropertyAccess<'a> {
    dispatch_receiver: Option<ExprId>,
    extension_receiver: Option<ExprId>,
    context_arguments: &'a [ExprId],
    target: PropertyId,
    operation: ExprId,
}

/// How a plain member access (no receiver or context parameters beyond its dispatch receiver) is
/// expressed once realized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberAccess {
    /// A semantic [`IrExpr::PropertyRead`]/[`IrExpr::PropertyWrite`] the target resolves itself.
    Semantic,
    /// Exactly one of an accessor call (direct, or through the accessor's dispatch slot) or a
    /// storage access, as `member_property_access` selects it. Every target dispatches a
    /// dispatched accessor through its own table, so the choice needs no per-target slot answer.
    Resolved,
    /// As [`Self::Resolved`], for a target that has no accessor table: a property with a declared
    /// accessor is reached by that accessor's name, any other by its storage.
    ResolvedByAccessor,
}

pub fn realize(ir: &mut IrFile) -> Result<Vec<RealizedLocalPropertyAccess>, PropertyId> {
    realize_with(ir, MemberAccess::Semantic)
}

pub fn realize_with(
    ir: &mut IrFile,
    members: MemberAccess,
) -> Result<Vec<RealizedLocalPropertyAccess>, PropertyId> {
    let mut realized = Vec::new();
    for raw in 0..ir.exprs.len() {
        let operation = raw as ExprId;
        let checked_expression = ir.exprs[raw].clone();
        let (replacement, target, read, layout) = match checked_expression {
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    substitutions: _,
                } = &**checked_op =>
            {
                let Some(layout) = ir.property_layout_at(operation, *target)? else {
                    continue;
                };
                let replacement = property_read(
                    ir,
                    members,
                    &layout,
                    CheckedPropertyAccess {
                        dispatch_receiver: *dispatch_receiver,
                        extension_receiver: *extension_receiver,
                        context_arguments,
                        target: *target,
                        operation,
                    },
                )?;
                (replacement, target, true, layout)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyWrite {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    value,
                    substitutions: _,
                } = &**checked_op =>
            {
                let Some(layout) = ir.property_layout_at(operation, *target)? else {
                    continue;
                };
                let replacement = property_write(
                    ir,
                    members,
                    &layout,
                    CheckedPropertyAccess {
                        dispatch_receiver: *dispatch_receiver,
                        extension_receiver: *extension_receiver,
                        context_arguments,
                        target: *target,
                        operation,
                    },
                    *value,
                )?;
                (replacement, target, false, layout)
            }
            _ => continue,
        };
        let direct_member = matches!(
            layout,
            IrLocalPropertyLayout::Member {
                ref context_parameters,
                ..
            } if context_parameters.is_empty()
        );
        // A module accessor call keeps its declaration's parameter vector (contexts, receiver,
        // value), the checked fact an ordinary call carries for representation boundaries. A getter
        // call also yields its declaration's result, as any other call of that accessor does; a
        // generic `T` merely specialized at this read stays the declared one.
        if let IrExpr::Call { callee, .. } = &replacement {
            match &**callee {
                Callee::Virtual {
                    params: Some((parameters, ret)),
                    ..
                } => {
                    ir.call_declared_params
                        .insert(operation, parameters.clone().into_boxed_slice());
                    if read {
                        ir.call_declared_ret.insert(operation, *ret);
                    }
                }
                callee if read => {
                    if let Some(getter) = callee.source_function() {
                        let getter = &ir.functions[getter as usize];
                        let (parameters, ret) = (getter.params.clone(), getter.ret);
                        ir.call_declared_ret.insert(operation, ret);
                        ir.call_declared_params
                            .entry(operation)
                            .or_insert_with(|| parameters.into_boxed_slice());
                    }
                }
                _ => {}
            }
        }
        // A resolved read of a `lateinit` static is guarded where it is read. A target that has no
        // guard node to emit (JavaScript) keeps the plain storage read.
        let replacement = match replacement {
            IrExpr::GetStatic(index)
                if members == MemberAccess::Resolved && ir.statics[index as usize].is_lateinit =>
            {
                let name = ir.statics[index as usize].name.clone();
                let operand = ir.add_expr(IrExpr::GetStatic(index));
                IrExpr::LateinitCheck { operand, name }
            }
            other => other,
        };
        // A positionless dispatch receiver is the call's own start, so it takes the call's line.
        // A leading context argument does not: kotlinc reads that parameter with no offsets, and
        // the next operand (or the invoke) marks the line. Painting the argument would open the
        // line on the context load.
        let receiver_operand = match &replacement {
            IrExpr::Call {
                dispatch_receiver, ..
            } => *dispatch_receiver,
            IrExpr::PropertyRead { receiver, .. } | IrExpr::PropertyWrite { receiver, .. } => {
                *receiver
            }
            _ => None,
        };
        if let (Some(operand), Some(line)) = (receiver_operand, ir.source_line(operation)) {
            if ir.is_positionless(operand) && line != 0 {
                ir.build_operand_at_operation_start(operand, line);
            }
        }
        ir.exprs[raw] = replacement;
        realized.push(RealizedLocalPropertyAccess {
            operation,
            target: *target,
            read,
            direct_member,
        });
    }
    Ok(realized)
}

fn property_read(
    ir: &IrFile,
    members: MemberAccess,
    layout: &IrLocalPropertyLayout,
    access: CheckedPropertyAccess<'_>,
) -> Result<IrExpr, PropertyId> {
    let CheckedPropertyAccess {
        dispatch_receiver,
        extension_receiver,
        context_arguments,
        target,
        operation,
    } = access;
    match layout {
        IrLocalPropertyLayout::TopLevelStorage {
            storage,
            getter,
            qualifier,
            ..
        } => {
            if !static_dispatch_matches(ir, *qualifier, dispatch_receiver)
                || extension_receiver.is_some()
                || !context_arguments.is_empty()
            {
                Err(target)
            } else if let Some(getter) = getter {
                Ok(IrExpr::Call {
                    callee: Box::new(accessor_callee(ir, *getter)),
                    dispatch_receiver: None,
                    args: Vec::new(),
                })
            } else {
                Ok(IrExpr::GetStatic(*storage))
            }
        }
        IrLocalPropertyLayout::TopLevelAccessor {
            getter,
            receiver,
            context_parameters,
            ..
        } => {
            if context_arguments.len() != context_parameters.len() {
                return Err(target);
            }
            let mut args = context_arguments.to_vec();
            match (receiver, dispatch_receiver, extension_receiver) {
                (None, None, None) => {}
                (Some(_), None, Some(receiver)) => args.push(receiver),
                _ => return Err(target),
            }
            Ok(IrExpr::Call {
                callee: Box::new(accessor_callee(ir, *getter)),
                dispatch_receiver: None,
                args,
            })
        }
        IrLocalPropertyLayout::MemberExtension {
            owner,
            interface,
            getter,
            receiver,
            ty,
            context_parameters,
            ..
        } => {
            if context_arguments.len() != context_parameters.len() {
                return Err(target);
            }
            let dispatch = dispatch_receiver.ok_or(target)?;
            let extension = extension_receiver.ok_or(target)?;
            let mut args = context_arguments.to_vec();
            args.push(extension);
            Ok(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: *owner,
                    name: ir
                        .functions
                        .get(*getter as usize)
                        .map(|function| function.name.clone())
                        .ok_or(target)?,
                    descriptor: String::new(),
                    params: Some((
                        context_parameters
                            .iter()
                            .copied()
                            .chain(std::iter::once(*receiver))
                            .collect(),
                        *ty,
                    )),
                    interface: *interface,
                    module_target: None,
                    target: Some(IrVirtualTarget::PropertyGetter(
                        crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                    )),
                }),
                dispatch_receiver: Some(dispatch),
                args,
            })
        }
        IrLocalPropertyLayout::Member {
            class,
            owner,
            interface,
            name,
            getter,
            ty,
            context_parameters,
            property,
            ..
        } => {
            if context_arguments.len() != context_parameters.len() || extension_receiver.is_some() {
                return Err(target);
            }
            let receiver = dispatch_receiver.ok_or(target)?;
            if context_arguments.is_empty() && members != MemberAccess::Semantic {
                return resolved_member(
                    ir,
                    MemberTarget {
                        class: *class,
                        property: *property,
                        owner: *owner,
                        name,
                        ty: *ty,
                        target,
                    },
                    AccessorRole::Getter,
                    members,
                    receiver,
                    None,
                );
            }
            if context_arguments.is_empty() {
                return Ok(IrExpr::PropertyRead {
                    receiver: Some(receiver),
                    owner: *owner,
                    name: name.clone(),
                    ty: *ty,
                    interface: *interface,
                    operation: Some(operation),
                    declaration: None,
                });
            }
            let class_declaration = &ir.classes[*class as usize];
            Ok(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: *owner,
                    name: getter
                        .and_then(|getter| ir.functions.get(getter as usize))
                        .map(|function| function.name.clone())
                        .ok_or(target)?,
                    descriptor: String::new(),
                    params: Some((context_parameters.clone(), *ty)),
                    interface: *interface
                        || class_declaration.is_interface
                        || class_declaration.is_annotation,
                    module_target: None,
                    target: Some(IrVirtualTarget::PropertyGetter(
                        crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                    )),
                }),
                dispatch_receiver: Some(receiver),
                args: context_arguments.to_vec(),
            })
        }
    }
}

fn property_write(
    ir: &IrFile,
    members: MemberAccess,
    layout: &IrLocalPropertyLayout,
    access: CheckedPropertyAccess<'_>,
    value: ExprId,
) -> Result<IrExpr, PropertyId> {
    let CheckedPropertyAccess {
        dispatch_receiver,
        extension_receiver,
        context_arguments,
        target,
        operation,
    } = access;
    match layout {
        IrLocalPropertyLayout::TopLevelStorage {
            storage,
            setter,
            qualifier,
            ..
        } => {
            if !static_dispatch_matches(ir, *qualifier, dispatch_receiver)
                || extension_receiver.is_some()
                || !context_arguments.is_empty()
            {
                Err(target)
            } else if let Some(setter) = setter {
                Ok(IrExpr::Call {
                    callee: Box::new(accessor_callee(ir, *setter)),
                    dispatch_receiver: None,
                    args: vec![value],
                })
            } else {
                Ok(IrExpr::SetStatic {
                    index: *storage,
                    value,
                })
            }
        }
        IrLocalPropertyLayout::TopLevelAccessor {
            setter,
            receiver,
            context_parameters,
            ..
        } => {
            let setter = setter.ok_or(target)?;
            if context_arguments.len() != context_parameters.len() {
                return Err(target);
            }
            let mut args = context_arguments.to_vec();
            match (receiver, dispatch_receiver, extension_receiver) {
                (None, None, None) => {}
                (Some(_), None, Some(receiver)) => args.push(receiver),
                _ => return Err(target),
            }
            args.push(value);
            Ok(IrExpr::Call {
                callee: Box::new(accessor_callee(ir, setter)),
                dispatch_receiver: None,
                args,
            })
        }
        IrLocalPropertyLayout::Member {
            class,
            owner,
            interface,
            name,
            setter,
            ty,
            mutable,
            context_parameters,
            property,
            ..
        } => {
            if context_arguments.len() != context_parameters.len()
                || !mutable
                || extension_receiver.is_some()
            {
                return Err(target);
            }
            let receiver = dispatch_receiver.ok_or(target)?;
            if context_arguments.is_empty() && members != MemberAccess::Semantic {
                return resolved_member(
                    ir,
                    MemberTarget {
                        class: *class,
                        property: *property,
                        owner: *owner,
                        name,
                        ty: *ty,
                        target,
                    },
                    AccessorRole::Setter,
                    members,
                    receiver,
                    Some(value),
                );
            }
            if context_arguments.is_empty() {
                return Ok(IrExpr::PropertyWrite {
                    receiver: Some(receiver),
                    owner: *owner,
                    name: name.clone(),
                    value,
                    ty: *ty,
                    interface: *interface,
                    operation: Some(operation),
                });
            }
            Ok(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: *owner,
                    name: setter
                        .and_then(|setter| ir.functions.get(setter as usize))
                        .map(|function| function.name.clone())
                        .ok_or(target)?,
                    descriptor: String::new(),
                    params: Some((
                        context_parameters
                            .iter()
                            .copied()
                            .chain(std::iter::once(*ty))
                            .collect(),
                        Ty::Unit,
                    )),
                    interface: *interface,
                    module_target: None,
                    target: Some(IrVirtualTarget::PropertySetter(
                        crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                    )),
                }),
                dispatch_receiver: Some(receiver),
                args: context_arguments
                    .iter()
                    .copied()
                    .chain(std::iter::once(value))
                    .collect(),
            })
        }
        IrLocalPropertyLayout::MemberExtension {
            owner,
            interface,
            name: _,
            getter: _,
            setter,
            receiver,
            ty,
            context_parameters,
            dispatched: _,
        } => {
            if context_arguments.len() != context_parameters.len() || setter.is_none() {
                return Err(target);
            }
            let dispatch = dispatch_receiver.ok_or(target)?;
            let extension = extension_receiver.ok_or(target)?;
            Ok(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: *owner,
                    name: setter
                        .and_then(|setter| ir.functions.get(setter as usize))
                        .map(|function| function.name.clone())
                        .ok_or(target)?,
                    descriptor: String::new(),
                    params: Some((
                        context_parameters
                            .iter()
                            .copied()
                            .chain([*receiver, *ty])
                            .collect(),
                        Ty::Unit,
                    )),
                    interface: *interface,
                    module_target: None,
                    target: Some(IrVirtualTarget::PropertySetter(
                        crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                    )),
                }),
                dispatch_receiver: Some(dispatch),
                args: context_arguments
                    .iter()
                    .copied()
                    .chain([extension, value])
                    .collect(),
            })
        }
    }
}

struct MemberTarget<'a> {
    class: crate::ir::ClassId,
    property: u32,
    owner: TypeName,
    name: &'a str,
    ty: Ty,
    target: PropertyId,
}

/// The one realization of a plain member read (`value: None`) or write: a call of the accessor
/// the access dispatches through or calls directly, or the property's backing field.
fn resolved_member(
    ir: &IrFile,
    member: MemberTarget<'_>,
    role: AccessorRole,
    members: MemberAccess,
    receiver: ExprId,
    value: Option<ExprId>,
) -> Result<IrExpr, PropertyId> {
    let MemberTarget {
        class,
        property,
        owner,
        name,
        ty,
        target,
    } = member;
    let declared = ir.classes[class as usize]
        .properties
        .get(property as usize)
        .ok_or(target)?;
    let declared_accessor = match role {
        AccessorRole::Getter => declared.getter,
        AccessorRole::Setter => declared.setter,
    };
    let (access, name) = if members == MemberAccess::ResolvedByAccessor {
        match (declared_accessor, declared.backing_field) {
            (Some(accessor), _) => (
                MemberPropertyAccess::Dispatch(()),
                ir.functions[accessor as usize].name.as_str(),
            ),
            (None, Some(field)) => (MemberPropertyAccess::Field(field), name),
            (None, None) => return Err(target),
        }
    } else {
        (
            member_property_access(ir, class, property as usize, role, |_| Some(()))
                .ok_or(target)?,
            name,
        )
    };
    Ok(match (access, value) {
        (MemberPropertyAccess::Dispatch(()), _) => {
            let virtual_target = match role {
                AccessorRole::Getter => IrVirtualTarget::PropertyGetter(
                    crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                ),
                AccessorRole::Setter => IrVirtualTarget::PropertySetter(
                    crate::fir::ResolvedPropertyOverrideTarget::Module(target),
                ),
            };
            IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner,
                    name: name.to_owned(),
                    descriptor: String::new(),
                    params: Some(match value {
                        None => (Vec::new(), ty),
                        Some(_) => (vec![ty], Ty::Unit),
                    }),
                    interface: ir.classes[class as usize].is_interface,
                    module_target: None,
                    target: Some(virtual_target),
                }),
                dispatch_receiver: Some(receiver),
                args: value.into_iter().collect(),
            }
        }
        (MemberPropertyAccess::Accessor(accessor), _) => IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: accessor,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: Some(receiver),
            args: value.into_iter().collect(),
        },
        (MemberPropertyAccess::Field(index), None) => IrExpr::GetField {
            receiver,
            class,
            index,
        },
        (MemberPropertyAccess::Field(index), Some(value)) => IrExpr::SetField {
            receiver,
            class,
            index,
            value,
        },
    })
}

fn static_dispatch_matches(
    ir: &IrFile,
    qualifier: Option<TypeName>,
    dispatch: Option<ExprId>,
) -> bool {
    match (qualifier, dispatch) {
        (None, None) => true,
        (Some(expected), Some(dispatch)) => matches!(
            ir.exprs.get(dispatch as usize),
            Some(IrExpr::SingletonValue { classifier }) if *classifier == expected
        ),
        (None, Some(_)) | (Some(_), None) => false,
    }
}
