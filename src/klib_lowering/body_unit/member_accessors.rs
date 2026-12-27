//! Link calls through serialized KLIB property accessors.

use super::*;

impl<'s> Linker<'_, 's> {
    pub(super) fn link_accessor_call(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibAccessorIdSignature,
    ) -> Result<LinkedAccessorCall, KlibBodyDeclineReason> {
        let unsupported = || {
            KlibBodyDeclineReason::UnsupportedOperation(
                "a call through a property accessor signature",
            )
        };
        let identity = self.accessor_identity(callee)?;
        if let Some(linked) = self.program_accessor(ir, &identity)? {
            return Ok(linked);
        }
        if let Some(constant) = self.constant_accessor(&identity) {
            return Ok(LinkedAccessorCall::Constant(constant));
        }
        if let Some(linked) = self.js_external(ir, &identity) {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        // An accessor the unit emits is called as any function of the unit is: a member of a class
        // it materializes, as the class's other members are, or a top-level accessor.
        if let Some(linked) = self.installed_member(ir, &identity)? {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        if let Some(linked) = self.materialized_member_accessor(ir, &identity)? {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        if let Some(linked) = self.private_class_member(ir, &identity)? {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        if let Some(linked) = self.private_interface_member(ir, &identity)? {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        if let Some(linked) = self.top_level_accessor(ir, &identity)? {
            return Ok(LinkedAccessorCall::Function(Box::new(linked)));
        }
        // Retained exports, target plans, and checked virtual dispatch slots authorize use
        // of the provider's exact property contract.
        if !self
            .sources
            .externals
            .get(&identity)
            .is_some_and(|external| external.realizes_accessor())
            && !self.is_earlier_abstract_accessor(&identity)
            && !self.is_virtual_default_accessor(&identity)
        {
            return Err(unsupported());
        }
        let (selected, mut linked) = self.provider_accessor(&identity)?;
        // The exact external callable names an accessor's own formals in the substitutions its
        // read carries; an accessor without formals of its own needs no such name.
        if linked.type_parameters.is_empty() {
            return Ok(LinkedAccessorCall::Property(linked));
        }
        let (callable, realization) = self
            .sources
            .declarations
            .external_callable_by_dependency(&identity)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        let selected_accessor = selected.accessor().ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "the selected accessor has no property identity".to_owned(),
            )
        })?;
        let realized_accessor = realization.klib_body_accessor.as_ref().ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "the selected external callable is not a property accessor".to_owned(),
            )
        })?;
        if realized_accessor.property != selected_accessor.property
            || realized_accessor.role != selected_accessor.role
        {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "the external callable resolves another accessor of the property".to_owned(),
            ));
        }
        linked.callable = Some(callable);
        Ok(LinkedAccessorCall::Property(linked))
    }

    /// The compile-time constant the getter `identity` reads, when the provider declares its
    /// property one: a library that serializes no IR holds such a value in its metadata alone.
    fn constant_accessor(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<crate::libraries::LibraryConst> {
        let (_, realization) = self
            .sources
            .declarations
            .external_callable_by_dependency(identity)?;
        let property = realization.callable.external_property_identity?;
        self.sources
            .declarations
            .external_property(property)?
            .compile_time_constant
    }

    /// The declaration an accessor signature of the active module's body names.
    pub(super) fn accessor_identity(
        &self,
        callee: &KlibAccessorIdSignature,
    ) -> Result<KlibDependencyCallable, KlibBodyDeclineReason> {
        let signature = KlibDeclarationSignature::Accessor(callee.clone());
        match self
            .sources
            .bodies
            .linked_origin(&self.active_module, &signature)
        {
            KlibCalleeOrigin::Exact(identity) => Ok(identity),
            KlibCalleeOrigin::Missing => Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call through a property accessor signature",
            )),
            KlibCalleeOrigin::Ambiguous => Err(KlibBodyDeclineReason::AmbiguousCalleeOrigin(
                Box::new(callee.property().clone()),
            )),
        }
    }

    /// The accessor the provider selected for `identity`, with its authenticated contract.
    pub(super) fn provider_accessor(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<(KlibBodyCallable<'s>, LinkedAccessor), KlibBodyDeclineReason> {
        let selected = match self.sources.callees.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a getter declaration".to_owned(),
                ))
            }
            None => return Err(KlibBodyDeclineReason::Unjoined),
        };
        let linked =
            super::super::accessor_calls::authenticate_export(selected, self.sources.bodies)?
                .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                    "a dependency property accessor without an exact accessor contract",
                ))?;
        Ok((selected, linked))
    }

    /// Whether `identity` is an abstract accessor of a class an earlier unit realized and this
    /// unit does not declare: a call of it dispatches through the member's frozen declaration.
    fn is_earlier_abstract_accessor(&self, identity: &KlibDependencyCallable) -> bool {
        let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(identity) else {
            return false;
        };
        let Some((_, declaration)) = self.sources.bodies.function(identity) else {
            return false;
        };
        is_abstract_member(declaration)
            && !self.functions.contains_key(identity)
            && self.class_realized_earlier(callables[0])
            && self.sources.callees.reference_target(identity).is_some()
    }

    /// The closure authorized ordinary dispatch through this interface accessor's declaration.
    fn is_virtual_default_accessor(&self, identity: &KlibDependencyCallable) -> bool {
        self.sources.callees.member_edge(identity).is_some()
            && self.sources.callees.reference_target(identity).is_some()
            && self.sources.bodies.is_interface_default(identity)
    }

    /// The accessor of a property of a class whose members the unit emits, when it has a body or
    /// is abstract.
    fn materialized_member_accessor(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<LinkedCallee>, KlibBodyDeclineReason> {
        if self.sources.externals.contains_key(identity) {
            return Ok(None);
        }
        let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(identity) else {
            return Ok(None);
        };
        let selected = callables[0];
        if selected.accessor().is_none()
            || !selected
                .class_contract()
                .is_some_and(crate::libraries::KlibBodyClassContract::emits_members)
        {
            return Ok(None);
        }
        let Some((arena, declaration)) = self.sources.bodies.function(identity) else {
            return Ok(None);
        };
        // An abstract accessor is declared with its class, as an abstract member function is,
        // and a call of it dispatches to the instance's override.
        let abstract_ = is_abstract_member(declaration);
        if !abstract_ && !matches!(declaration.body, Some(KlibIrBody::Block(_))) {
            return Ok(None);
        }
        // An abstract accessor of a class an earlier unit realized is that unit's dispatch slot,
        // which no body here implements.
        if abstract_
            && !self.functions.contains_key(identity)
            && self.class_realized_earlier(selected)
        {
            return Ok(None);
        }
        let selected = selected_callable_for_header_purpose(
            Some(SelectedKlibCallables::Variants(callables)),
            HeaderPurpose::Body(None),
            arena,
            declaration,
            Some(self.sources.bodies),
        )?
        .expect("a selected bucket holds a callable");
        self.value_member(ir, identity, selected, arena, declaration)
            .map(Some)
    }
}

impl<'s> Linker<'_, 's> {
    /// The exact declaration of the `indices` getter a loop calls, which dependency preparation
    /// reached as the loop's edge.
    pub(super) fn indices_getter_identity(
        &self,
        getter: &KlibAccessorIdSignature,
    ) -> Result<KlibDependencyCallable, KlibBodyDeclineReason> {
        let signature = KlibDeclarationSignature::Accessor(getter.clone());
        match self
            .sources
            .bodies
            .callee_origin(&self.active_module, &signature)
        {
            KlibCalleeOrigin::Exact(identity) => Ok(identity),
            // Dependency preparation omitted this getter's edge: the loop is not one this unit counts.
            KlibCalleeOrigin::Missing => Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a `for` loop over an `indices` getter without a provider declaration",
            )),
            KlibCalleeOrigin::Ambiguous => Err(KlibBodyDeclineReason::AmbiguousCalleeOrigin(
                Box::new(getter.property().clone()),
            )),
        }
    }
}

/// Whether `declaration` is an abstract member: a dispatch slot its class declares, with no body.
pub(super) fn is_abstract_member(declaration: &KlibIrFunction) -> bool {
    declaration.body.is_none()
        && crate::metadata::semantic::declaration_modality(declaration.base.flags)
            == crate::metadata::semantic::KotlinModality::Abstract
}
