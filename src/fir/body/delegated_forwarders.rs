//! Records concrete interface-delegation forwarders on checked FIR call and property sites.

use super::super::{
    CallableId, DelegatedPropertyLookup, PropertyId, ResolvedDelegatedMemberId,
    ResolvedDelegatedProperty, ResolvedFunctionOverrideTarget, ResolvedModuleIndex, ResolvedTy,
};
use super::{
    FirBody, FirCall, FirCallArgument, FirCallTarget, FirConversion, FirConversionKind, FirExprId,
    FirExprKind, FirPropertyDispatch, FirPropertyTarget, FirReceiver, FirStatementKind,
    FirSuperCallKind, InlineKind,
};
use crate::types::{value_conversion, TypeName, ValueConversion};

impl FirCall {
    /// The forwarder a call reaches by dispatch on its receiver. A `super` call names its own
    /// target, whose forwarder only says which signature that target declares.
    pub fn dispatched_forwarder(&self) -> Option<ResolvedDelegatedMemberId> {
        self.delegated_forwarder
            .filter(|_| !matches!(self.target, FirCallTarget::Super { .. }))
    }
}

fn receiver_class(body: &FirBody, receiver: Option<FirReceiver>) -> Option<TypeName> {
    let receiver = receiver?;
    let ty = match receiver.conversion.map(|conversion| conversion.kind) {
        Some(FirConversionKind::SmartCast { to, .. } | FirConversionKind::BoundView { to }) => {
            to.get()
        }
        _ => body.expr(receiver.value)?.ty.get(),
    };
    ty.non_null().obj_internal()
}

fn realized_callable(index: &ResolvedModuleIndex, callable: CallableId) -> CallableId {
    index
        .callable(callable)
        .and_then(|header| index.actual_callable_for_expect(header.declaration))
        .map_or(callable, |actual| actual.id)
}

fn realized_property(index: &ResolvedModuleIndex, property: PropertyId) -> PropertyId {
    index
        .property(property)
        .and_then(|header| {
            index.property_for_declaration(index.realized_declaration(header.declaration))
        })
        .unwrap_or(property)
}

/// The forwarder a `super` access enters: the one `owner`, or a class above it, writes for the
/// interface member the access selected, when that class supplies the member by delegation. The
/// access names that class's own member, so no bridge that also answers for the member is entered.
fn super_delegated_forwarder(
    index: &ResolvedModuleIndex,
    owner: TypeName,
    kind: FirSuperCallKind,
    declaration: Option<ResolvedFunctionOverrideTarget>,
) -> Option<ResolvedDelegatedMemberId> {
    let property = |property, write| {
        let target = DelegatedPropertyLookup::Module(realized_property(index, property));
        super_property_forwarder(index, owner, target, write)
    };
    match kind {
        FirSuperCallKind::Function => {
            let target = match declaration? {
                ResolvedFunctionOverrideTarget::Module(callable) => {
                    ResolvedFunctionOverrideTarget::Module(realized_callable(index, callable))
                }
                external => external,
            };
            index.function_forwarder(owner, target)
        }
        FirSuperCallKind::PropertyGetter(target) => property(target, false),
        FirSuperCallKind::PropertySetter(target) => property(target, true),
    }
}

/// As [`super_delegated_forwarder`], for an accessor of a property.
fn super_property_forwarder(
    index: &ResolvedModuleIndex,
    owner: TypeName,
    target: DelegatedPropertyLookup,
    write: bool,
) -> Option<ResolvedDelegatedMemberId> {
    let forwarder = index.property_forwarder(owner, target)?;
    let property = index.delegated_property(forwarder)?;
    (!write || property.setter.is_some()).then_some(forwarder)
}

/// The forwarder a property access reaches: by dispatch on its receiver, or in the class a `super`
/// access names.
fn property_access_forwarder(
    body: &FirBody,
    index: &ResolvedModuleIndex,
    access: &FirPropertyTarget,
    receiver: Option<FirReceiver>,
    write: bool,
) -> Option<ResolvedDelegatedMemberId> {
    let target = realized_property_target(index, access)?;
    match access {
        FirPropertyTarget::External {
            dispatch: FirPropertyDispatch::Super { owner, .. },
            ..
        } => super_property_forwarder(index, *owner, target, write),
        _ => index.delegated_property_for_receiver(receiver_class(body, receiver)?, target, write),
    }
}

fn realized_call_target(
    index: &ResolvedModuleIndex,
    target: &FirCallTarget,
) -> Option<ResolvedFunctionOverrideTarget> {
    match target {
        FirCallTarget::Module(callable) => {
            let realized = realized_callable(index, *callable);
            if index.callable(realized)?.is_inline() {
                return None;
            }
            Some(ResolvedFunctionOverrideTarget::Module(realized))
        }
        FirCallTarget::External {
            declaration,
            inline: InlineKind::None,
            ..
        } => Some(ResolvedFunctionOverrideTarget::External(*declaration)),
        FirCallTarget::External { .. }
        | FirCallTarget::Intrinsic { .. }
        | FirCallTarget::Classifier { .. }
        | FirCallTarget::Super { .. } => None,
    }
}

fn realized_property_target(
    index: &ResolvedModuleIndex,
    target: &FirPropertyTarget,
) -> Option<DelegatedPropertyLookup> {
    match target {
        FirPropertyTarget::Module {
            property,
            inline_splice: None,
        } => Some(DelegatedPropertyLookup::Module(realized_property(
            index, *property,
        ))),
        FirPropertyTarget::External { property, .. } => {
            Some(DelegatedPropertyLookup::External(*property))
        }
        FirPropertyTarget::Module {
            inline_splice: Some(_),
            ..
        } => None,
    }
}

fn call_delegated_forwarder(
    body: &FirBody,
    index: &ResolvedModuleIndex,
    call: &FirCall,
) -> Option<ResolvedDelegatedMemberId> {
    if let FirCallTarget::Super {
        owner,
        kind,
        declaration,
        ..
    } = &call.target
    {
        return super_delegated_forwarder(index, *owner, *kind, *declaration);
    }
    if call
        .arguments
        .iter()
        .any(|argument| matches!(argument, FirCallArgument::Default { .. }))
    {
        return None;
    }
    let receiver = receiver_class(body, call.dispatch_receiver)?;
    let target = realized_call_target(index, &call.target)?;
    index.delegated_function_for_receiver(receiver, target)
}

impl FirBody {
    /// Annotate checked virtual calls and property accesses on concrete receivers, and `super`
    /// accesses, that resolve to an inherited or declared interface-delegation forwarder.
    pub(crate) fn resolve_delegated_forwarders(&mut self, index: &ResolvedModuleIndex) {
        let selections: Vec<_> = (0..self.expressions.len())
            .filter_map(|raw| {
                let id = match &self.expressions[raw].kind {
                    FirExprKind::Call(call)
                    | FirExprKind::ComparisonCall { call, .. }
                    | FirExprKind::ContainmentCall { call, .. } => {
                        call_delegated_forwarder(self, index, call)?
                    }
                    FirExprKind::PropertyRead {
                        target,
                        dispatch_receiver,
                        ..
                    } => property_access_forwarder(self, index, target, *dispatch_receiver, false)?,
                    FirExprKind::PropertyWrite {
                        target,
                        dispatch_receiver,
                        ..
                    } => property_access_forwarder(self, index, target, *dispatch_receiver, true)?,
                    _ => return None,
                };
                Some((raw, id))
            })
            .collect();

        self.record_delegated_forwarders(index, selections);

        for expr in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expr.kind {
                body.resolve_delegated_forwarders(index);
            }
        }
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.resolve_delegated_forwarders(index);
            }
        }
        for body in &mut self.inline_nested_declaration_bodies {
            body.resolve_delegated_forwarders(index);
        }
    }

    fn record_delegated_forwarders(
        &mut self,
        index: &ResolvedModuleIndex,
        selections: Vec<(usize, ResolvedDelegatedMemberId)>,
    ) {
        let types = if selections.is_empty() {
            Vec::new()
        } else {
            self.expressions.iter().map(|expr| expr.ty).collect()
        };
        for (raw, id) in selections {
            match &mut self.expressions[raw].kind {
                FirExprKind::Call(call)
                | FirExprKind::ComparisonCall { call, .. }
                | FirExprKind::ContainmentCall { call, .. } => {
                    call.delegated_forwarder = Some(id);
                }
                FirExprKind::PropertyRead {
                    extension_receiver,
                    context_arguments,
                    delegated_forwarder,
                    ..
                } => {
                    *delegated_forwarder = Some(id);
                    if let Some(property) = index.delegated_property(id) {
                        widen_receivers(&types, property, extension_receiver, context_arguments);
                    }
                }
                FirExprKind::PropertyWrite {
                    extension_receiver,
                    context_arguments,
                    value,
                    conversion,
                    delegated_forwarder,
                    ..
                } => {
                    *delegated_forwarder = Some(id);
                    if let Some(property) = index.delegated_property(id) {
                        widen_receivers(&types, property, extension_receiver, context_arguments);
                        *conversion = widened_to(&types, *value, *conversion, property.ty);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The widening of `value` into a slot the forwarder declares as `slot`. The access was checked
/// against the interface's own declaration, whose type parameter only a reference fills; the
/// forwarder may take the narrower value itself.
fn widened_to(
    types: &[ResolvedTy],
    value: FirExprId,
    conversion: Option<FirConversion>,
    slot: ResolvedTy,
) -> Option<FirConversion> {
    let Some(FirConversion {
        origin,
        kind: FirConversionKind::NullabilityWidening { .. },
    }) = conversion
    else {
        return conversion;
    };
    let value = types.get(value.raw() as usize)?;
    (value_conversion(value.get(), slot.get()) == Some(ValueConversion::NullabilityWidening))
        .then_some(FirConversion {
            origin,
            kind: FirConversionKind::NullabilityWidening { to: slot },
        })
}

/// [`widened_to`] for the extension receiver and context arguments of a property access.
fn widen_receivers(
    types: &[ResolvedTy],
    property: &ResolvedDelegatedProperty,
    extension: &mut Option<FirReceiver>,
    contexts: &mut [FirReceiver],
) {
    let extension_slot = property
        .getter
        .extension_receiver_parameter
        .and_then(|parameter| property.getter.parameters.get(parameter as usize));
    if let (Some(receiver), Some(&slot)) = (extension, extension_slot) {
        receiver.conversion = widened_to(types, receiver.value, receiver.conversion, slot);
    }
    for (argument, parameter) in contexts.iter_mut().zip(&property.context_parameters) {
        argument.conversion = widened_to(types, argument.value, argument.conversion, parameter.ty);
    }
}
