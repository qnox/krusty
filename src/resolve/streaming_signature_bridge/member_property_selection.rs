//! Selection-time result and publication facts for a qualified member-property read.

use super::ProductionSignatureSemantics;
use crate::resolve::selected_result_aliases::SelectionInputs;
use crate::resolve::selected_result_publication::{
    CompactSelectedResultPublication, SelectedSignature,
};
use crate::types::Ty;

impl ProductionSignatureSemantics<'_> {
    /// The property type call syntax consults for an `invoke` callee: one still being computed has
    /// no type, so it offers no callee.
    pub(super) fn invoke_callee_property_type(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        spelling: &str,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        crate::fir::DiagnosticId::probe(
            self.selected_member_property_type(scope, receiver, spelling, None, demand),
        )
    }

    pub(super) fn selected_member_property_type(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        spelling: &str,
        publication_origin: Option<crate::fir::OriginId>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let implicit_receivers = self.implicit_receivers(scope);
        let inputs = SelectionInputs::new(Some(receiver), &[]);
        let selected = self.with_resolver(scope, |resolver| {
            resolver.select_member_property_applicable_where(receiver, spelling, |property| {
                let context_types = property.getter.params.get(..property.context_count)?;
                super::super::context_argument_types(
                    &implicit_receivers,
                    context_types,
                    &crate::symbol_resolver::SourceOracle(&source),
                )
                .map(|_| (true, property.context_count))
            })
        });
        crate::trace_compiler!(
            "signature",
            "member property selection receiver={receiver:?} name={spelling} result={:?}",
            selected.as_ref().map(|selected| selected.ty),
        );
        let selected = match selected {
            Ok(selected) => selected,
            Err(_) => {
                let extension = self.with_resolver(scope, |resolver| {
                    resolver
                        .select_extension_property(receiver, spelling)
                        .ok()
                        .flatten()
                });
                let Ok(extension) = extension else {
                    // A singleton's value also names its classifier's associated properties:
                    // `Charsets.UTF_8` reads the `@JvmField` an object declares, which the provider
                    // publishes in the classifier's namespace rather than as an instance member.
                    let Some(classifier) = receiver
                        .non_null()
                        .obj_internal()
                        .filter(|classifier| self.classifier_is_singleton(*classifier))
                    else {
                        return Ok(None);
                    };
                    return Ok(self
                        .select_qualified_associated_property(scope, classifier, spelling, demand)?
                        .map(|selected| selected.result));
                };
                self.commit_postponed_assignability(scope, extension.receiver, receiver);
                let publication = publication_origin.map(|_| {
                    CompactSelectedResultPublication::callable(
                        &extension.getter,
                        SelectedSignature::of_getter(&extension),
                        Box::new([]),
                        Box::new([]),
                        Box::new([]),
                    )
                });
                let finish = |result: crate::fir::ResolvedTy, alias| {
                    if let (Some(origin), Some(publication)) =
                        (publication_origin, publication.clone())
                    {
                        self.record_final_selected_publication(
                            origin,
                            publication.with_result_alias(alias),
                            result,
                            inputs,
                        );
                    }
                    result
                };
                if let Some(source) = extension.source_key {
                    if let Some(signature) = self.demanded_source_signature(
                        Some(scope),
                        extension.stable_declaration,
                        demand,
                    )? {
                        let alias = signature.result_alias();
                        return self
                            .apply_demanded_source_property(source, receiver, &signature)
                            .map(|result| finish(result, alias))
                            .map(Some);
                    }
                }
                return crate::fir::ResolvedTy::new(extension.ty)
                    .map(|result| finish(result, None))
                    .map(Some)
                    .map_err(|_| Self::failure());
            }
        };
        let publication = publication_origin.and_then(|_| {
            let member = selected.read(receiver)?;
            Some(CompactSelectedResultPublication::member(
                &member.member,
                selected.declaration_receiver,
                Box::new([]),
                Box::new([]),
                Box::new([]),
            ))
        });
        let finish = |result: crate::fir::ResolvedTy, alias| {
            if let (Some(origin), Some(publication)) = (publication_origin, publication.clone()) {
                self.record_final_selected_publication(
                    origin,
                    publication.with_result_alias(alias),
                    result,
                    inputs,
                );
            }
            result
        };
        if let Some(property) = selected.property.as_ref() {
            if let Some(declaration) = property.stable_declaration {
                if self
                    .headers
                    .stub(declaration)
                    .is_some_and(|stub| stub.signature_inference.is_some())
                {
                    let signature = demand(declaration)?;
                    let alias = signature.result_alias();
                    let result = self
                        .apply_dispatch_owner(
                            receiver,
                            property.owner,
                            None,
                            signature.result.get(),
                        )
                        .projection_read_ty();
                    return crate::fir::ResolvedTy::new(result)
                        .map(|result| finish(result, alias))
                        .map(Some)
                        .map_err(|_| Self::failure());
                }
            }
            if let Some(signature) =
                self.demanded_member_signature(property.stable_declaration, demand)?
            {
                let alias = signature.result_alias();
                let result = self
                    .apply_dispatch_owner(receiver, property.owner, None, signature.result.get())
                    .projection_read_ty();
                return crate::fir::ResolvedTy::new(result)
                    .map(|result| finish(result, alias))
                    .map(Some)
                    .map_err(|_| Self::failure());
            }
        }
        crate::fir::ResolvedTy::new(selected.ty)
            .map(|result| finish(result, None))
            .map(Some)
            .map_err(|_| Self::failure())
    }
}
