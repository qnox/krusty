//! Publication facts retained from compact-signature call selection.
//!
//! Selection records one provider-neutral declaration contract by origin. The compact graph later
//! supplies its recursively published operands and the evaluator's final result; this collaborator
//! projects the declaration interval without lookup or overload reselection.

use super::ProductionSignatureSemantics;
use crate::resolve::selected_result_aliases::{rebind_to_published, SelectionInputs};
use crate::resolve::selected_result_publication::{
    whole_array_arguments, CompactSelectedResultPublication, SelectedMember,
};
use crate::types::{Ty, TyKind};

impl ProductionSignatureSemantics<'_> {
    /// The result a selected member or extension hands its enclosing call. A result formal no
    /// input fixes stays open, as a top-level callee's does, so the enclosing parameter can fix it.
    pub(super) fn open_result(
        selected: &crate::libraries::FunctionInfo,
        type_arguments: &[Ty],
        expected: Option<crate::fir::ResolvedTy>,
        result: Ty,
    ) -> Ty {
        if selected.constructor.is_some() {
            return result;
        }
        crate::symbol_resolver::CallArgKind::open_producer_result(
            Some(&selected.semantic_signature()),
            type_arguments,
            expected.map(crate::fir::ResolvedTy::get),
        )
        .unwrap_or(result)
    }

    /// The member `selected` as the selection instantiated it, with the publication of the call
    /// whose source `call` arguments it took.
    pub(super) fn selected_member_publication(
        selected: &crate::libraries::FunctionInfo,
        result: Ty,
        parameters: Vec<Ty>,
        call: (&[crate::fir::ResolvedSigCallArgument<'_>], bool),
        type_arguments: &[Ty],
    ) -> (
        crate::libraries::LibraryMember,
        CompactSelectedResultPublication,
    ) {
        let (arguments, trailing_lambda) = call;
        CompactSelectedResultPublication::member_call(
            selected,
            result,
            parameters,
            Self::selected_argument_parameters(selected, arguments, trailing_lambda),
            whole_array_arguments(arguments),
            type_arguments.into(),
        )
    }

    /// The publication of a call `selected` through a receiver: a member or constructor as the
    /// selection instantiated it, else an extension with its instantiated `parameters`.
    pub(super) fn selected_call_publication(
        selected: &crate::libraries::FunctionInfo,
        result: Ty,
        parameters: Vec<Ty>,
        call: (&[crate::fir::ResolvedSigCallArgument<'_>], bool),
        type_arguments: &[Ty],
    ) -> (
        Option<crate::libraries::LibraryMember>,
        Option<Vec<Ty>>,
        CompactSelectedResultPublication,
    ) {
        if selected.kind == crate::libraries::FnKind::Member || selected.constructor.is_some() {
            let (member, publication) = Self::selected_member_publication(
                selected,
                result,
                parameters,
                call,
                type_arguments,
            );
            return (Some(member), None, publication);
        }
        let (arguments, trailing_lambda) = call;
        let publication = CompactSelectedResultPublication::extension(
            selected,
            result,
            &parameters,
            Self::selected_argument_parameters(selected, arguments, trailing_lambda),
            whole_array_arguments(arguments),
            type_arguments.into(),
        );
        (None, Some(parameters), publication)
    }

    pub(super) fn forget_selected_result_publication(&self, origin: crate::fir::OriginId) {
        self.selected_calls.forget_publication(origin);
        self.selected_aliases.record(origin, None);
    }

    pub(super) fn record_selected_result_publication(
        &self,
        origin: crate::fir::OriginId,
        publication: CompactSelectedResultPublication,
        inputs: SelectionInputs<'_>,
    ) {
        self.selected_aliases
            .record_applied(origin, &publication, inputs, self.table);
        self.selected_calls.record_publication(origin, publication);
    }

    pub(super) fn record_selected_constructor_publication(
        &self,
        origin: crate::fir::OriginId,
        declaration: &crate::symbol_resolver::SelectedConstructorDeclaration,
        selected: Ty,
        parameter_by_argument: Box<[Option<u32>]>,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        explicit_type_arguments: &[Ty],
    ) {
        let Some(owner) = selected.non_null().obj_internal() else {
            return;
        };
        let parameters = declaration.declaration.generic_sig.as_ref().map_or_else(
            || declaration.declaration.params.clone(),
            |signature| signature.params.clone(),
        );
        let bounds = declaration
            .type_parameters
            .type_param_bounds
            .iter()
            .map(|bounds| {
                bounds
                    .first()
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
            })
            .collect();
        self.selected_calls.record_publication(
            origin,
            CompactSelectedResultPublication::constructor(
                owner,
                crate::types::TyParamName::all(&declaration.type_parameters.type_params),
                bounds,
                parameters,
                selected,
                parameter_by_argument,
                declaration.declaration.call_sig.vararg_index,
                whole_array_arguments(arguments),
                explicit_type_arguments.into(),
            ),
        );
    }

    pub(super) fn record_source_selected_publication(
        &self,
        origin: crate::fir::OriginId,
        publication: CompactSelectedResultPublication,
        signature: &crate::fir::ResolvedSignature,
        result: crate::fir::ResolvedTy,
        inputs: SelectionInputs<'_>,
    ) {
        let publication = publication.with_result_alias(signature.result_alias());
        self.record_final_selected_publication(origin, publication, result, inputs);
    }

    pub(super) fn record_final_selected_publication(
        &self,
        origin: crate::fir::OriginId,
        publication: CompactSelectedResultPublication,
        result: crate::fir::ResolvedTy,
        inputs: SelectionInputs<'_>,
    ) {
        let publication = publication.with_selected(result.get());
        self.record_selected_result_publication(origin, publication, inputs);
    }

    pub(super) fn finish_selected_member_publication(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        type_arguments: &[Ty],
        expected: Option<crate::fir::ResolvedTy>,
        selected: SelectedMember,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedMemberCall, crate::fir::DiagnosticId> {
        let SelectedMember {
            receiver,
            result,
            member,
            source_declaration,
            argument_types,
            publication,
        } = selected;
        let inputs = SelectionInputs::new(Some(receiver.get()), &argument_types);
        if let Some(member) = member.as_ref() {
            if let Some(signature) =
                self.demanded_member_signature(member.stable_declaration, demand)?
            {
                let parameters = signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                self.record_scoped_member_constraints(
                    scope,
                    receiver.get(),
                    member,
                    &parameters,
                    &argument_types,
                );
                let ty = self.apply_demanded_member_expecting(
                    scope,
                    member,
                    super::demanded_source_call::DemandedSourceCall::with_mapped_arguments(
                        Some(receiver.get()),
                        &signature,
                        &argument_types,
                        type_arguments,
                        expected.map(crate::fir::ResolvedTy::get),
                    ),
                )?;
                self.record_source_selected_publication(
                    origin,
                    publication,
                    &signature,
                    ty,
                    inputs,
                );
                return Ok(crate::fir::ResolvedMemberCall {
                    ty: Some(ty),
                    declaration: member.stable_declaration,
                });
            }
            let parameters = member
                .generic_sig
                .as_ref()
                .map(|signature| signature.params.as_slice())
                .unwrap_or(&member.params);
            self.record_scoped_member_constraints(
                scope,
                receiver.get(),
                member,
                parameters,
                &argument_types,
            );
        }
        if let Some(declaration) = source_declaration {
            // A selected source extension is typed from its own demanded signature, located by its
            // stable identity: a member extension imported from an object has no top-level key.
            let signature = demand(declaration)?;
            let call = super::demanded_source_call::DemandedSourceCall::with_mapped_arguments(
                Some(receiver.get()),
                &signature,
                &argument_types,
                type_arguments,
                expected.map(crate::fir::ResolvedTy::get),
            );
            let ty = self.apply_demanded_declared_callable(scope, declaration, call)?;
            self.record_source_selected_publication(origin, publication, &signature, ty, inputs);
            return Ok(crate::fir::ResolvedMemberCall {
                ty: Some(ty),
                declaration: Some(declaration),
            });
        }
        let declaration = member.and_then(|member| member.stable_declaration);
        let ty = crate::fir::ResolvedTy::new(result).ok();
        if ty.is_none() && declaration.is_none() {
            return Err(Self::failure());
        }
        self.record_selected_result_publication(origin, publication, inputs);
        Ok(crate::fir::ResolvedMemberCall { ty, declaration })
    }
}

impl crate::fir::SelectedResultPublicationSemantics for ProductionSignatureSemantics<'_> {
    fn call_result_abbreviations(
        &self,
        origin: crate::fir::OriginId,
        published: Option<crate::fir::ResolvedTy>,
        written: &[Option<crate::fir::ResolvedTypeAbbreviation>],
    ) -> Option<crate::fir::ResolvedTypeAbbreviations> {
        let inferred = self.selected_calls.inferred_abbreviation(origin);
        let own = match (self.selected_calls.abbreviation(origin), published) {
            (Some(own), Some(published)) => {
                Some(rebind_to_published(own, inferred.as_ref(), published.get()))
            }
            (own, _) => own.or_else(|| self.selected_aliases.abbreviation(origin)),
        };
        let nested = self.selected_calls.publication(origin);
        crate::fir::ResolvedTypeAbbreviations::new(
            own.into_iter().chain(
                nested
                    .into_iter()
                    .flat_map(|nested| nested.written_type_argument_abbreviations(written)),
            ),
        )
    }

    fn open_result_expectation(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        sibling: crate::fir::ResolvedTy,
    ) -> Option<crate::fir::ResolvedTy> {
        self.selected_calls
            .publication(origin)?
            .open_result_expectation(self.table, scope, sibling)
    }

    fn call_result_publication(
        &self,
        _scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        receiver: Option<(crate::fir::ResolvedTy, crate::fir::ResolvedTy)>,
        arguments: &[(crate::fir::ResolvedTy, crate::fir::ResolvedTy)],
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let Some(publication) = self.selected_calls.publication(origin) else {
            return Ok(None);
        };
        let receiver = receiver.map(|(ordinary, published)| (ordinary.get(), published.get()));
        let arguments = arguments
            .iter()
            .map(|(ordinary, published)| (ordinary.get(), published.get()))
            .collect::<Vec<_>>();
        let published = publication.publish(receiver, &arguments, |ordinary, published, owner| {
            let ordinary = self
                .table
                .applied_hierarchy(ordinary)
                .into_iter()
                .find(|(candidate, _, _)| *candidate == owner)
                .map(|(_, applied, _)| applied)?;
            let published = self
                .table
                .applied_hierarchy(published)
                .into_iter()
                .find(|(candidate, _, _)| *candidate == owner)
                .map(|(_, applied, _)| applied)?;
            let TyKind::Obj(published_owner, arguments) = published.non_null().kind() else {
                return None;
            };
            (published_owner == owner).then_some((ordinary, arguments.to_vec()))
        });
        Self::resolved(published).map(Some)
    }
}
