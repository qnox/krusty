//! Records concrete interface-delegation forwarders on checked FIR call and property sites.

use super::super::{DelegatedPropertyLookup, ResolvedFunctionOverrideTarget, ResolvedModuleIndex};
use super::{
    FirBody, FirCall, FirCallArgument, FirCallTarget, FirConversionKind, FirExprKind,
    FirPropertyTarget, FirReceiver, FirStatementKind, InlineKind,
};
use crate::types::TypeName;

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

fn realized_call_target(
    index: &ResolvedModuleIndex,
    target: &FirCallTarget,
) -> Option<ResolvedFunctionOverrideTarget> {
    match target {
        FirCallTarget::Module(callable) => {
            let realized = index
                .callable(*callable)
                .and_then(|header| index.actual_callable_for_expect(header.declaration))
                .map_or(*callable, |actual| actual.id);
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
        } => {
            let realized = index
                .property(*property)
                .and_then(|header| {
                    index.property_for_declaration(index.realized_declaration(header.declaration))
                })
                .unwrap_or(*property);
            Some(DelegatedPropertyLookup::Module(realized))
        }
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
) -> Option<super::super::ResolvedDelegatedMemberId> {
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
    /// Annotate checked virtual calls and property accesses on concrete receivers that resolve to
    /// an inherited or declared interface-delegation forwarder.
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
                    } => {
                        let receiver = receiver_class(self, *dispatch_receiver)?;
                        let target = realized_property_target(index, target)?;
                        index.delegated_property_for_receiver(receiver, target, false)?
                    }
                    FirExprKind::PropertyWrite {
                        target,
                        dispatch_receiver,
                        ..
                    } => {
                        let receiver = receiver_class(self, *dispatch_receiver)?;
                        let target = realized_property_target(index, target)?;
                        index.delegated_property_for_receiver(receiver, target, true)?
                    }
                    _ => return None,
                };
                Some((raw, id))
            })
            .collect();

        for (raw, id) in selections {
            match &mut self.expressions[raw].kind {
                FirExprKind::Call(call)
                | FirExprKind::ComparisonCall { call, .. }
                | FirExprKind::ContainmentCall { call, .. } => {
                    call.delegated_forwarder = Some(id);
                }
                FirExprKind::PropertyRead {
                    delegated_forwarder,
                    ..
                }
                | FirExprKind::PropertyWrite {
                    delegated_forwarder,
                    ..
                } => {
                    *delegated_forwarder = Some(id);
                }
                _ => {}
            }
        }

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
}
