//! Selection-time result and publication facts for a qualified member-property read.

use super::ProductionSignatureSemantics;
use crate::resolve::receiver_capture::projection_capture::settled;
use crate::resolve::selected_result_aliases::SelectionInputs;
use crate::resolve::selected_result_publication::{
    CompactSelectedResultPublication, SelectedSignature,
};
use crate::types::Ty;

/// Origin of a member-property lookup so expectation probes never trigger eager forward-read
/// diagnostics while value reads and direct invocations report them.
#[derive(Clone, Copy)]
pub(super) enum MemberPropertyOrigin {
    Read(crate::fir::OriginId),
    Invoke(crate::fir::OriginId),
    Probe,
}

impl MemberPropertyOrigin {
    fn publication_origin(self) -> Option<crate::fir::OriginId> {
        match self {
            Self::Read(origin) => Some(origin),
            Self::Invoke(_) | Self::Probe => None,
        }
    }

    fn eager_origin(self) -> Option<crate::fir::OriginId> {
        match self {
            Self::Read(origin) | Self::Invoke(origin) => Some(origin),
            Self::Probe => None,
        }
    }
}

impl ProductionSignatureSemantics<'_> {
    /// The property type call syntax consults for an `invoke` callee: one still being computed has
    /// no type, so it offers no callee.
    pub(super) fn invoke_callee_property_type(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        spelling: &str,
        origin: Option<crate::fir::OriginId>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let origin = origin.map_or(MemberPropertyOrigin::Probe, MemberPropertyOrigin::Invoke);
        crate::fir::DiagnosticId::probe(
            self.selected_member_property_type(scope, receiver, spelling, origin, demand),
        )
    }

    pub(super) fn selected_member_property_type(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        spelling: &str,
        origin: MemberPropertyOrigin,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let publication_origin = origin.publication_origin();
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let implicit_receivers = self.implicit_receivers(scope);
        let captures =
            super::super::receiver_capture::projection_capture::CallCaptures::new(&source);
        let captured_receiver = captures.operand(receiver);
        let inputs = SelectionInputs::new(Some(receiver), &[]);
        let finish = |publication: &Option<CompactSelectedResultPublication>,
                      result: crate::fir::ResolvedTy,
                      alias| {
            if let (Some(origin), Some(publication)) = (publication_origin, publication.clone()) {
                let publication = settled(Some(&captures), publication);
                self.record_final_selected_publication(
                    origin,
                    publication.with_result_alias(alias),
                    result,
                    inputs,
                );
            }
            result
        };
        let selected = self.with_resolver(scope, |resolver| {
            resolver.select_member_property_applicable_where(
                captured_receiver,
                spelling,
                |property| {
                    let context_types = property.getter.params.get(..property.context_count)?;
                    super::super::context_argument_types(
                        &implicit_receivers,
                        context_types,
                        &crate::symbol_resolver::SourceOracle(&source),
                    )
                    .map(|_| (true, property.context_count))
                },
            )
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
                        .select_extension_property(captured_receiver, spelling)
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
                if let Some(source) = extension.source_key {
                    let signature = match origin.eager_origin() {
                        Some(eager_origin) => self.demanded_eager_source_signature(
                            scope,
                            extension.stable_declaration,
                            eager_origin,
                            demand,
                        )?,
                        None => {
                            self.demanded_source_signature(extension.stable_declaration, demand)?
                        }
                    };
                    if let Some(signature) = signature {
                        let alias = signature.result_alias();
                        return self
                            .apply_demanded_source_property(
                                source,
                                captured_receiver,
                                &signature,
                                &captures,
                            )
                            .map(|result| Some(finish(&publication, result, alias)));
                    }
                }
                return crate::fir::ResolvedTy::new(captures.published_result(extension.ty))
                    .map(|result| Some(finish(&publication, result, None)))
                    .map_err(|_| Self::failure());
            }
        };
        if let (Some(origin), Some(property)) = (publication_origin, selected.property.as_ref()) {
            let file = self.headers.scopes.file(scope.source);
            let stable = self.with_resolver(scope, |resolver| {
                Some(resolver.read_permits_smart_cast(
                    scope.source.raw(),
                    receiver,
                    property,
                    file.is_some_and(|file| file.smart_cast_value_class_components),
                ))
            });
            self.selected_aliases
                .record_stable_read(origin, stable.unwrap_or(false));
        }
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
        if let Some(property) = selected.property.as_ref() {
            if let Some(signature) =
                self.demanded_member_signature(property.stable_declaration, demand)?
            {
                let result = self
                    .apply_dispatch_owner(
                        captured_receiver,
                        property.owner,
                        None,
                        signature.result.get(),
                    )
                    .projection_read_ty();
                return crate::fir::ResolvedTy::new(captures.published_result(result))
                    .map(|result| Some(finish(&publication, result, signature.result_alias())))
                    .map_err(|_| Self::failure());
            }
        }
        crate::fir::ResolvedTy::new(captures.published_result(selected.ty))
            .map(|result| Some(finish(&publication, result, None)))
            .map_err(|_| Self::failure())
    }
}
