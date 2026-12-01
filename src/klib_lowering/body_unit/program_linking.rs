//! Linking a library body's use of a class the module being compiled redeclares to the module's
//! declaration.
//!
//! The program links one declaration per signature, and the module being compiled wins every
//! signature it declares (see [`super::ProgramRedeclarations`]). A library member of such a
//! class is therefore never materialized from the library: a call of it, or an access of its
//! property, names the module's member as another file of the module names it.

use super::*;

impl<'s> Linker<'_, 's> {
    /// The library declaration `identity` selects, when it is a member of a class the module
    /// redeclares, with that class.
    fn redeclared_member(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(KlibBodyCallable<'s>, TypeName)> {
        let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(identity) else {
            return None;
        };
        let selected = *callables.first()?;
        let owner = match selected.declaration_owner() {
            Some(crate::types::SemanticCallableOwner::Classifier(owner))
                if self.program.redeclares(owner) =>
            {
                owner
            }
            _ => return None,
        };
        // Singleton variants of one edge select one declaration, so each names the same member of the
        // same class.
        callables
            .iter()
            .all(|variant| {
                variant.name() == selected.name()
                    && variant.declaration_owner() == selected.declaration_owner()
            })
            .then_some((selected, owner))
    }

    /// The module's property an accessor `identity` of a class the module redeclares reads or
    /// writes, published in `ir` as another file of the module publishes a property it accesses.
    /// `None` when `identity` is no member of such a class.
    pub(super) fn program_accessor(
        &self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<LinkedAccessorCall>, KlibBodyDeclineReason> {
        let Some((selected, owner)) = self.redeclared_member(identity) else {
            return Ok(None);
        };
        let accessor = selected.accessor().ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a redeclared class's accessor has no property identity".to_owned(),
            )
        })?;
        let (property, record) = self.program.property(owner, &accessor.name).ok_or(
            KlibBodyDeclineReason::UnsupportedOperation(
                "a redeclared class's property the module declares with another shape",
            ),
        )?;
        if !record.owner_type_parameters.is_empty() || !record.type_parameters.is_empty() {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a generic redeclared class's property",
            ));
        }
        ir.referenced_module_properties
            .insert(*property, record.clone());
        Ok(Some(LinkedAccessorCall::Program {
            property: *property,
            write: accessor.is_setter(),
            owner,
            ty: record.ty,
        }))
    }

    /// The module's member function a call of `identity`, a member of a class the module
    /// redeclares, dispatches to, published in `ir` as another file of the module publishes a
    /// member it calls. `None` when `identity` is no member of such a class.
    pub(super) fn program_member(
        &self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<LinkedCallee>, KlibBodyDeclineReason> {
        let Some((selected, owner)) = self.redeclared_member(identity) else {
            return Ok(None);
        };
        let (callable, record) = self
            .program
            .function(owner, selected.name(), selected.params())
            .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                "a redeclared class's member the module declares with another signature",
            ))?;
        if selected.context_count() != 0
            || !record.owner_type_parameters.is_empty()
            || !record.type_parameters.is_empty()
        {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a generic or contextual member of a redeclared class",
            ));
        }
        ir.referenced_module_callables
            .insert(*callable, record.clone());
        let params = record.parameters.to_vec();
        Ok(Some(LinkedCallee {
            callee: Callee::Virtual {
                owner,
                name: record.name.to_string(),
                descriptor: String::new(),
                params: Some((params.clone(), record.result)),
                interface: record.owner_kind == Some(crate::ir::IrClassifierKind::Interface),
                module_target: Some(*callable),
                target: Some(crate::ir::IrVirtualTarget::Function(
                    crate::fir::ResolvedFunctionOverrideTarget::Module(*callable),
                )),
            },
            receiver: Some(Ty::obj_name(owner)),
            params,
            ret: record.result,
            context_count: 0,
            singleton_dispatch: None,
            type_parameters: Vec::new(),
            type_parameter_bounds: Some(Vec::new()),
            class_type_parameters: Vec::new(),
            parameter_defaults: Vec::new(),
            edge: super::super::CallEdge::default(),
        }))
    }

    /// Whether `classifier` is an object the module redeclares, whose value a library body reads
    /// as another file of the module reads it: its record is published in `ir`.
    pub(super) fn program_singleton(
        &self,
        ir: &mut IrFile,
        classifier: TypeName,
    ) -> Result<bool, KlibBodyDeclineReason> {
        if !self.program.redeclares(classifier) {
            return Ok(false);
        }
        let record = self
            .program
            .classifier(classifier)
            .filter(|record| record.singleton)
            .ok_or(KlibBodyDeclineReason::SignatureMismatch(
                "a library object the module redeclares as another kind of class".to_owned(),
            ))?;
        ir.referenced_module_classifiers.insert(classifier, record);
        Ok(true)
    }
}
