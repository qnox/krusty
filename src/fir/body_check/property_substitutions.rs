//! Generic substitution recovery for checked source and external property accesses.

use super::*;

struct PropertySubstitutionShape<'a> {
    declaration: Option<DeclarationId>,
    external_identity: Option<crate::fir::ExternalCallableId>,
    formals: &'a [crate::types::TyParamName],
    declared_receiver: Option<Ty>,
    declared_specialized: Ty,
    selected_receiver: Option<Ty>,
    selected_type: Ty,
}

impl BodyFirChecker<'_> {
    pub(super) fn selected_property_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        selected: &crate::libraries::PropertyInfo,
        setter: bool,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let accessor = if setter {
            let Some(setter) = selected.setter.as_ref() else {
                return Ok(Box::new([]));
            };
            setter
        } else {
            &selected.getter
        };
        self.selected_accessor_substitutions(
            expression,
            declaration,
            accessor,
            selected.receiver,
            selected.ty,
            setter,
        )
    }

    /// Type arguments of a selected getter, recovered from its generic signature and the receiver
    /// and result the reference or read already specialized. A callable reference has no selected
    /// generic-call record, so this reconstructs the same substitutions a property read publishes.
    pub(super) fn selected_getter_substitutions(
        &self,
        expression: ExprId,
        declaration: DeclarationId,
        getter: &crate::libraries::LibraryCallable,
        selected_receiver: Option<Ty>,
        selected_type: Ty,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        self.selected_accessor_substitutions(
            expression,
            Some(declaration),
            getter,
            selected_receiver,
            selected_type,
            false,
        )
    }

    /// Type arguments of a selected member-extension property read or write. Dependency accessors
    /// carry their normalized `generic_sig`; same-module declarations supply their formals and
    /// declared receiver/result signature on the module index.
    pub(super) fn member_extension_property_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        accessor: Option<&crate::libraries::LibraryCallable>,
        selected_receiver: Ty,
        selected_type: Ty,
        setter: bool,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        if let Some(accessor) = accessor.filter(|callable| callable.generic_sig.is_some()) {
            return self.selected_accessor_substitutions(
                expression,
                declaration,
                accessor,
                Some(selected_receiver),
                selected_type,
                setter,
            );
        }
        let Some(declaration) = declaration else {
            return Ok(Box::new([]));
        };
        let formals = (0..)
            .map_while(|ordinal| self.index.type_parameter(declaration, ordinal))
            .filter_map(|parameter| self.index.type_parameter_semantic_name(parameter))
            .map(crate::types::TyParamName::new)
            .collect::<Vec<_>>();
        if formals.is_empty() {
            return Ok(Box::new([]));
        }
        let declared_receiver = self
            .index
            .property_for_declaration(declaration)
            .and_then(|property| self.index.property(property))
            .and_then(|header| header.extension_receiver)
            .map(ResolvedTy::get);
        let Some(declared_type) = self
            .index
            .signature(declaration)
            .map(|signature| signature.result.get())
        else {
            return Ok(Box::new([]));
        };
        self.materialize_property_substitutions(
            expression,
            PropertySubstitutionShape {
                declaration: Some(declaration),
                external_identity: None,
                formals: &formals,
                declared_receiver,
                declared_specialized: declared_type,
                selected_receiver: Some(selected_receiver),
                selected_type,
            },
        )
    }

    pub(super) fn selected_accessor_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        accessor: &crate::libraries::LibraryCallable,
        selected_receiver: Option<Ty>,
        selected_type: Ty,
        setter: bool,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(generic) = accessor.generic_sig.as_deref() else {
            return Ok(Box::new([]));
        };
        // Kotlin admits a reified formal only on an inline accessor, and no provider records which
        // formals of an inline dependency accessor are reified; its read binds none here.
        if declaration.is_none() && accessor.inline.can_inline() {
            return Ok(Box::new([]));
        }
        let specialized = if setter {
            generic.params.last().copied()
        } else {
            Some(generic.ret)
        };
        let Some(specialized) = specialized else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStablePropertyTarget,
            ));
        };
        self.materialize_property_substitutions(
            expression,
            PropertySubstitutionShape {
                declaration,
                external_identity: accessor.external_identity,
                formals: &generic.formals,
                declared_receiver: generic.receiver,
                declared_specialized: specialized,
                selected_receiver,
                selected_type,
            },
        )
    }

    fn materialize_property_substitutions(
        &self,
        expression: ExprId,
        shape: PropertySubstitutionShape<'_>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        if let (Some(declared), Some(actual)) = (shape.declared_receiver, shape.selected_receiver) {
            crate::symbol_resolver::unify_inferred_ty(declared, actual, &mut bindings);
        }
        crate::symbol_resolver::unify_inferred_ty(
            shape.declared_specialized,
            shape.selected_type,
            &mut bindings,
        );
        shape
            .formals
            .iter()
            .enumerate()
            .filter_map(|(ordinal, formal)| {
                bindings
                    .get(formal.as_str())
                    .copied()
                    .map(|value| (ordinal, value))
            })
            .map(|(ordinal, value)| {
                let ordinal = u32::try_from(ordinal).map_err(|_| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
                let missing_target = || {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStablePropertyTarget,
                    )
                };
                let external = shape.external_identity.map(|callable| {
                    crate::fir::FirTypeParameterRef::External { callable, ordinal }
                });
                let (parameter, reified) = match shape.declaration {
                    Some(declaration) => {
                        let parameter = self
                            .index
                            .type_parameter(declaration, ordinal)
                            .ok_or_else(missing_target)?;
                        let header = self
                            .index
                            .type_parameter_header(parameter)
                            .ok_or_else(missing_target)?;
                        (
                            external.unwrap_or_else(|| parameter.into()),
                            header.flags.is_reified(),
                        )
                    }
                    // A non-inline dependency accessor: its provider identity names the formal,
                    // which cannot be reified.
                    None => (external.ok_or_else(missing_target)?, false),
                };
                let value = self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    value,
                )?;
                Ok(FirTypeSubstitution {
                    parameter,
                    reified,
                    value,
                    reified_runtime: self.reified_substitution_runtime(reified, value, None),
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()
            .map(Vec::into_boxed_slice)
    }
}
