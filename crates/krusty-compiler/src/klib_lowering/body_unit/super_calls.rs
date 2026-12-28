//! `super` calls: the member, a function or a property accessor, runs without dispatch, so its
//! serialized declaration must carry a body, and a unit that emits an interface default for the
//! call itself declares it as a method no class table numbers.

use super::*;

impl Linker<'_, '_> {
    /// The member `callee` a `super` call runs. It links as any call of the member does, except
    /// that an interface body the closure froze as emitted for a `super` call is declared in the
    /// unit and run directly.
    pub(super) fn link_super_call(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        let identity = self.callee_identity(callee)?;
        match self.link_super_default(ir, &identity)? {
            Some(linked) => Ok(linked),
            None => self.link(ir, callee),
        }
    }

    pub(super) fn link_super_accessor_call(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibAccessorIdSignature,
    ) -> Result<LinkedAccessorCall, KlibBodyDeclineReason> {
        let identity = self.accessor_identity(callee)?;
        match self.link_super_default(ir, &identity)? {
            Some(linked) => Ok(LinkedAccessorCall::Function(Box::new(linked))),
            None => self.link_accessor(ir, callee),
        }
    }

    fn link_super_default(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<LinkedCallee>, KlibBodyDeclineReason> {
        let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(identity) else {
            return Ok(None);
        };
        if !self.sources.callees.is_object_default(identity)
            || self.sources.externals.contains_key(identity)
        {
            return Ok(None);
        }
        let selected = callables[0];
        let (arena, declaration) = self.sources.bodies.function(identity).ok_or_else(|| {
            KlibBodyDeclineReason::CalleeDeclined(Box::new(KlibBodyDecline::new(
                identity.declaration.clone(),
                KlibBodyDeclineReason::Unjoined,
            )))
        })?;
        self.value_member(ir, identity, selected, arena, declaration)
            .map(Some)
    }

    /// Whether the serialized declaration of the member a `super` call names carries a body.
    pub(super) fn super_member_has_body(
        &self,
        member: &KlibDeclarationSignature,
    ) -> Result<bool, KlibBodyDeclineReason> {
        let identity = match member {
            KlibDeclarationSignature::Public(callee) => self.callee_identity(callee)?,
            KlibDeclarationSignature::Accessor(accessor) => match self
                .sources
                .bodies
                .linked_origin(&self.active_module, member)
            {
                KlibCalleeOrigin::Exact(identity) => identity,
                KlibCalleeOrigin::Missing => {
                    return Err(KlibBodyDeclineReason::UnsupportedOperation(
                        "a `super` call of an accessor no library serializes",
                    ))
                }
                KlibCalleeOrigin::Ambiguous => {
                    return Err(KlibBodyDeclineReason::AmbiguousCalleeOrigin(Box::new(
                        accessor.property().clone(),
                    )))
                }
            },
            KlibDeclarationSignature::FileLocal { .. } => {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a `super` call of a file-local member",
                ))
            }
        };
        let declined = || match member {
            KlibDeclarationSignature::Public(callee) => {
                KlibBodyDeclineReason::UnsupportedCallee(Box::new(callee.clone()))
            }
            _ => KlibBodyDeclineReason::UnsupportedOperation(
                "a `super` call of an accessor whose declaration this unit cannot read",
            ),
        };
        self.sources
            .bodies
            .function_has_body(&identity)
            .ok_or_else(declined)
    }
}
