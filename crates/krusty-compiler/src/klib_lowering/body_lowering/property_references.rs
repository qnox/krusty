//! A property reference as a `KProperty` value: the checked reference source lowering makes of a
//! reference to a dependency property, reading and writing it through the accessors its provider
//! selected.

use super::*;
use crate::fir::{
    FirCallableReferenceBinding, FirPropertyDispatch, FirPropertyReferenceTarget,
    FirPropertyTarget, ResolvedTy,
};
use crate::ir::IrCheckedOperation;
use crate::metadata::klib_ir::tree::{KlibIrExpr, KlibIrExprKind};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol};

impl BodyLowering<'_> {
    /// The `KProperty` value `reference` is, typed `ty`, with the one receiver it binds.
    pub(super) fn property_reference(&mut self, reference: &KlibIrExpr, ty: Ty) -> Lowered<ExprId> {
        let accessors = super::super::property_references::reflected_accessors(
            self.arena, reference,
        )
        .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
            "a property reference without its accessors",
        ))?;
        let bound = match &reference.kind {
            // A receiver the reference leaves out is the one its invocation supplies: the
            // reference is unbound, as the one a property delegate receives.
            KlibIrExprKind::PropertyReference { access, .. } => super::calls::arguments(access)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            KlibIrExprKind::RichPropertyReference { bound_values, .. } => bound_values.clone(),
            _ => unreachable!("reflected accessors belong to a property reference"),
        };
        if let KlibIrSignature::Accessor(signature) = &accessors.getter.signature {
            if let Some(emitted) =
                self.linker
                    .link_emitted_property(self.ir, signature, &self.types)?
            {
                let setter = match accessors.setter {
                    Some(setter) => {
                        let KlibIrSignature::Accessor(signature) = &setter.signature else {
                            return unsupported(
                                "a property reference through a file-private accessor",
                            );
                        };
                        let Some(written) =
                            self.linker
                                .link_emitted_property(self.ir, signature, &self.types)?
                        else {
                            return Err(mismatch(
                                "an emitted property's setter is not emitted with its getter",
                            ));
                        };
                        if written.owner != emitted.owner || written.name != emitted.name {
                            return Err(mismatch(
                                "an emitted property's setter belongs to another property",
                            ));
                        }
                        Some(written.getter)
                    }
                    None => None,
                };
                return self.emitted_property_reference(&emitted, setter, &bound, ty);
            }
        }
        if let Some(emitted) = self.object_property(&accessors.getter.signature) {
            if accessors.setter.is_some() {
                return unsupported("a reference to a mutable property of an emitted class");
            }
            return self.emitted_property_reference(&emitted, None, &bound, ty);
        }
        if let (KlibIrSignature::FileLocal { .. }, Some(property)) =
            (&accessors.getter.signature, reflected_property(reference))
        {
            let emitted = self.linker.link_file_private_property(
                self.ir,
                &accessors.getter.signature,
                property,
            )?;
            if accessors.setter.is_some() {
                return unsupported("a reference to a mutable property private to its file");
            }
            return self.emitted_property_reference(&emitted, None, &bound, ty);
        }
        let getter = self.reflected_accessor(accessors.getter, false)?;
        let setter = accessors
            .setter
            .map(|setter| self.reflected_accessor(setter, true))
            .transpose()?;
        if let Some(setter) = &setter {
            if setter.1.receiver != getter.1.receiver
                || setter.1.extension_receiver != getter.1.extension_receiver
            {
                return Err(mismatch(
                    "a property reference's setter takes other receivers than its getter",
                ));
            }
        }
        let linked = &getter.1;
        let receiver = linked.receiver.or_else(|| {
            linked
                .extension_receiver
                .then(|| linked.params.first().copied())
                .flatten()
        });
        let property_type = linked.ret;
        let (binding, receiver_value) = match (bound.as_slice(), receiver) {
            ([], None) => (FirCallableReferenceBinding::Static, None),
            ([], Some(_)) => (FirCallableReferenceBinding::Unbound, None),
            (&[value], Some(receiver)) => (
                FirCallableReferenceBinding::Bound,
                Some(self.operand(value, receiver)?),
            ),
            _ => {
                return Err(mismatch(
                    "a property reference binds other receivers than its property declares",
                ))
            }
        };
        let unbound = match binding {
            FirCallableReferenceBinding::Unbound => receiver.into_iter().collect(),
            _ => Vec::new(),
        };
        let (dispatch_receiver, extension_receiver) = if linked.extension_receiver {
            (None, receiver_value)
        } else {
            (receiver_value, None)
        };
        let resolved = |ty: Ty| {
            ResolvedTy::new(ty).map_err(|_| mismatch("a property reference has an unresolved type"))
        };
        let reflection_owner = linked.receiver.map(resolved).transpose()?;
        let extension = linked.extension_receiver;
        let getter = getter.0;
        let mutable = setter.is_some();
        let reference = self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::PropertyReference {
                target: FirPropertyReferenceTarget::External {
                    reflection_owner,
                    getter: Box::new(getter),
                    setter: setter.map(|(target, _)| Box::new(target)),
                    extension_receiver: extension,
                    property_type: resolved(property_type)?,
                    // A linked reflected accessor is never generic.
                    setter_substitutions: Box::new([]),
                },
                delegated: false,
                binding,
                dispatch_receiver,
                extension_receiver,
                context_arguments: Vec::new(),
                mutable,
                substitutions: Vec::new(),
                adaptation: None,
                function_type: Some(Ty::fun(unbound, property_type)),
            },
        )));
        Ok(self.typed(reference, ty))
    }

    /// The `KProperty` value a reference to a property of an emitted class is: the property
    /// named by its declared spelling, read by calling the emitted getter and written, when the
    /// property has a setter, by calling the emitted setter.
    fn emitted_property_reference(
        &mut self,
        emitted: &EmittedProperty,
        setter: Option<crate::ir::FunId>,
        bound: &[KlibIrExprId],
        ty: Ty,
    ) -> Lowered<ExprId> {
        let resolved = |ty: Ty| {
            ResolvedTy::new(ty).map_err(|_| mismatch("a property reference has an unresolved type"))
        };
        let (binding, receiver_value, unbound) = match (bound, emitted.owner) {
            ([], None) => (FirCallableReferenceBinding::Static, None, Vec::new()),
            ([], Some(owner)) => (FirCallableReferenceBinding::Unbound, None, vec![owner]),
            (&[value], Some(owner)) => (
                FirCallableReferenceBinding::Bound,
                Some(self.operand(value, owner)?),
                Vec::new(),
            ),
            _ => {
                return Err(mismatch(
                    "a property reference binds other receivers than its property declares",
                ))
            }
        };
        let reference = self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::PropertyReference {
                target: FirPropertyReferenceTarget::Emitted {
                    reflection_owner: emitted.owner.map(resolved).transpose()?,
                    name: emitted.name.clone(),
                    getter: emitted.getter,
                    setter,
                    property_type: resolved(emitted.ret)?,
                },
                delegated: false,
                binding,
                dispatch_receiver: receiver_value,
                extension_receiver: None,
                context_arguments: Vec::new(),
                mutable: setter.is_some(),
                substitutions: Vec::new(),
                adaptation: None,
                function_type: Some(Ty::fun(unbound, emitted.ret)),
            },
        )));
        Ok(self.typed(reference, ty))
    }

    /// The provider's accessor of the property a reference reaches through `accessor`, as the
    /// selected target a source reference records, with its linked contract.
    fn reflected_accessor(
        &mut self,
        accessor: &KlibIrSymbol,
        write: bool,
    ) -> Lowered<(FirPropertyTarget, LinkedAccessor)> {
        let KlibIrSignature::Accessor(signature) = &accessor.signature else {
            return unsupported("a property reference through a file-private accessor");
        };
        let linked = self.linker.link_reflected_accessor(self.ir, signature)?;
        if linked.write != write {
            return Err(mismatch(
                "a property reference names another accessor of its property",
            ));
        }
        if linked.context_count != 0 {
            return unsupported("a reference to a property with context parameters");
        }
        if linked.receiver.is_some() && linked.extension_receiver {
            return unsupported("a reference to a member extension property");
        }
        let resolved = |ty: Ty| {
            ResolvedTy::new(ty).map_err(|_| mismatch("a property accessor has an unresolved type"))
        };
        let parameters = linked.params[usize::from(linked.extension_receiver)..]
            .iter()
            .map(|parameter| resolved(*parameter))
            .collect::<Lowered<Vec<_>>>()?;
        let receiver = linked
            .receiver
            .or_else(|| {
                linked
                    .extension_receiver
                    .then(|| linked.params.first().copied())
                    .flatten()
            })
            .map(resolved)
            .transpose()?;
        let target = FirPropertyTarget::External {
            dispatch_type: receiver,
            property: linked.property,
            // The receiver a reference binds or leaves to `get`: the class's, or the extension's.
            receiver,
            parameters: parameters.into_boxed_slice(),
            result: resolved(linked.ret)?,
            extension_receiver_parameter: None,
            metadata_constant_read: false,
            semantic_role: None,
            dispatch: FirPropertyDispatch::Ordinary,
        };
        Ok((target, linked))
    }
}

/// The property symbol a reference reflects: its own target, or the one a serialized reference
/// without rich forms names through its access.
fn reflected_property(reference: &KlibIrExpr) -> Option<&KlibIrSymbol> {
    match &reference.kind {
        KlibIrExprKind::RichPropertyReference {
            reflection_target, ..
        } => reflection_target.as_ref(),
        KlibIrExprKind::PropertyReference { access, .. } => Some(&access.symbol),
        _ => None,
    }
}
