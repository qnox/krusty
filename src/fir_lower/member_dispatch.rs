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
    /// Apply the runtime subclass authenticated by a stable enum-entry declaration.
    pub(super) fn apply_enum_entry_receiver(
        &mut self,
        owner: crate::fir::DeclarationId,
        receiver: ExprId,
    ) -> Result<(ExprId, TypeName), super::FirLoweringFailure> {
        let class = self
            .ir
            .checked_enum_entry_classes
            .get(&owner)
            .copied()
            .ok_or(super::FirLoweringFailure::MissingLocalClass(owner))?;
        let classifier = self.ir.classes[class as usize].fq_name_id();
        let receiver = self.ir.add_expr(crate::ir::IrExpr::type_op(
            crate::ir::IrTypeOp::Cast,
            receiver,
            crate::types::Ty::obj_name(classifier),
        ));
        Ok((receiver, classifier))
    }

    /// A selected module property already owns its declaration. An entry-owned property requires
    /// that exact entry's receiver application before either an accessor or backing-field use.
    pub(super) fn module_property_receiver(
        &mut self,
        property: crate::fir::PropertyId,
        receiver: Option<FirReceiver>,
    ) -> Result<(Option<ExprId>, Option<TypeName>), super::FirLoweringFailure> {
        let declaration = self
            .index
            .property(property)
            .ok_or(super::FirLoweringFailure::MissingProperty(property))?
            .declaration;
        let anchor = self
            .index
            .declaration_anchor(declaration)
            .ok_or(super::FirLoweringFailure::MissingProperty(property))?;
        let owner = match anchor.owner {
            Some(owner) => {
                let owner_anchor = self
                    .index
                    .declaration_anchor(owner)
                    .ok_or(super::FirLoweringFailure::MissingProperty(property))?;
                (owner_anchor.kind == crate::fir::DeclarationKind::EnumEntry).then_some(owner)
            }
            None => None,
        };
        let dispatch_class = self.dispatch_class(receiver);
        let receiver = self.receiver(receiver)?;
        match owner {
            Some(owner) => {
                let receiver =
                    receiver.ok_or(super::FirLoweringFailure::MissingLocalClass(owner))?;
                let (receiver, classifier) = self.apply_enum_entry_receiver(owner, receiver)?;
                Ok((Some(receiver), Some(classifier)))
            }
            None => Ok((receiver, dispatch_class)),
        }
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

    /// The forwarder of `class` the member call of the selected dependency declaration `target` is
    /// bound to, when the class delegates the interface that declares it: kotlinc calls the
    /// class's own forwarder. A collection member with a special bridge keeps its interface
    /// signature, as in the forwarder. Two forwarders overriding one target cannot both be
    /// written: kotlinc requires the class to override it explicitly then, and that override is
    /// no forwarder, so the call keeps the interface member.
    pub(super) fn delegated_forwarder(
        &self,
        class: Option<TypeName>,
        target: crate::fir::ExternalCallableId,
    ) -> Option<Box<crate::ir::IrDelegatedForwarder>> {
        let declaration = self.index.classifier_declaration(class?)?;
        let header = self.index.classifier_header(declaration)?;
        let mut bound = header
            .interface_delegations
            .iter()
            .flat_map(|delegation| delegation.members.iter())
            .filter_map(|member| match member {
                crate::fir::ResolvedDelegatedMember::Function(function) => Some(function),
                crate::fir::ResolvedDelegatedMember::Property(_) => None,
            })
            .filter(|function| {
                function.overridden.iter().any(|overridden| {
                    overridden.target
                        == crate::fir::ResolvedFunctionOverrideTarget::External(target)
                        && overridden.collection_barrier.is_none()
                })
            });
        // Two forwarders override the same target only when the class writes an explicit override
        // (which kotlinc requires if omitted), so a unique match means the call goes through it.
        let (Some(function), None) = (bound.next(), bound.next()) else {
            return None;
        };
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
