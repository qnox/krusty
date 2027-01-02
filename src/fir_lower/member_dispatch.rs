//! Declared-owner applications and static classes of selected dispatch receivers.

use super::BodyLowering;
use crate::fir::{FirConversionKind, FirReceiver};
use crate::ir::ExprId;
use crate::types::TyKind;
use crate::types::TypeName;

/// The direct classifier a resolved receiver type names, never a type parameter's upper bound.
pub(super) fn static_class(ty: Option<crate::fir::ResolvedTy>) -> Option<TypeName> {
    match ty?.get().non_null().kind() {
        TyKind::Obj(class, _) => Some(class),
        _ => None,
    }
}

impl BodyLowering<'_> {
    /// A selected module property already owns its declaration.
    pub(super) fn module_property_receiver(
        &mut self,
        receiver: Option<FirReceiver>,
    ) -> Result<(Option<ExprId>, Option<TypeName>), super::FirLoweringFailure> {
        let dispatch_class = self.dispatch_class(receiver);
        Ok((self.receiver(receiver)?, dispatch_class))
    }

    /// The class type `receiver` statically has, after any smart cast: the class the checker
    /// selected the member through. A receiver of any other type (a type parameter) gives none.
    pub(super) fn dispatch_class(&self, receiver: Option<FirReceiver>) -> Option<TypeName> {
        let receiver = receiver?;
        match receiver.conversion.map(|conversion| conversion.kind) {
            Some(FirConversionKind::SmartCast { to, .. } | FirConversionKind::BoundView { to }) => {
                static_class(Some(to))
            }
            _ => self.unconverted_dispatch_class(receiver.value),
        }
    }

    /// The static class of an unconverted receiver.
    fn unconverted_dispatch_class(&self, receiver: crate::fir::FirExprId) -> Option<TypeName> {
        static_class(self.body.expr(receiver).map(|expression| expression.ty))
    }

    /// The class a resolved receiver type names, when it is a classifier.
    pub(super) fn static_class(ty: Option<crate::fir::ResolvedTy>) -> Option<TypeName> {
        static_class(ty)
    }

    pub(super) fn record_dispatch_class(&mut self, call: ExprId, class: Option<TypeName>) {
        if let Some(class) = class {
            self.ir.member_dispatch.classes.insert(call, class);
        }
    }

    pub(super) fn record_fake_override_siblings(
        &mut self,
        call: ExprId,
        siblings: &[crate::fir::ResolvedFunctionOverrideTarget],
    ) {
        if siblings.is_empty() {
            return;
        }
        let realized = siblings
            .iter()
            .copied()
            .map(|sibling| match sibling {
                crate::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                    crate::fir::ResolvedFunctionOverrideTarget::Module(
                        super::expect_realization::realized_callable(self.index, callable),
                    )
                }
                external => external,
            })
            .collect();
        self.ir
            .member_dispatch
            .fake_override_siblings
            .insert(call, realized);
    }

    /// The forwarder the member call of the selected dependency declaration `target` on `class` is
    /// bound to, when the class or one it extends delegates the interface that declares it: kotlinc
    /// calls that class's own forwarder. A member whose forwarder a special bridge enters keeps its
    /// interface signature.
    pub(super) fn delegated_forwarder(
        &self,
        class: Option<TypeName>,
        target: crate::fir::ExternalCallableId,
    ) -> Option<Box<crate::ir::IrDelegatedForwarder>> {
        let target = crate::fir::ResolvedFunctionOverrideTarget::External(target);
        let forwarder = self.index.delegated_function_for_receiver(class?, target)?;
        let function = self.index.delegated_function(forwarder)?;
        Some(Box::new(crate::ir::IrDelegatedForwarder {
            parameters: function
                .call
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect(),
            result: function.call.result.get(),
        }))
    }
}
