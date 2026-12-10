//! Facts about the type references a signature writes: the report of one that bound to no single
//! classifier, and the parameter names its function types spell.

use crate::types::Ty;

use super::streaming_signature_bridge::ProductionSignatureSemantics;

impl ProductionSignatureSemantics<'_> {
    /// Report a type reference that bound to no single classifier: kotlinc lists the equally
    /// visible classifiers of an ambiguous name, and names the unbound segment otherwise.
    pub(in crate::resolve) fn record_failed_type_reference(
        &self,
        diagnostic_scope: crate::fir::SignatureScope,
        lookup_scope: crate::fir::SignatureScope,
        span: crate::diag::Span,
        spelling: &str,
    ) -> crate::fir::DiagnosticId {
        match self
            .qualified_type_classifier_binding(lookup_scope, spelling)
            .1
        {
            Some(crate::symbol_resolver::ClassifierMiss::Ambiguous(candidates)) => {
                let message = match self.with_resolver(lookup_scope, |resolver| {
                    Some(super::ambiguous_classifier_message(
                        &candidates,
                        |candidate| resolver.classifier(candidate),
                    ))
                }) {
                    Ok(message) => message,
                    Err(diagnostic) => return diagnostic,
                };
                self.record_source_diagnostic_at(
                    diagnostic_scope.owner,
                    diagnostic_scope.source,
                    span,
                    message,
                )
            }
            Some(crate::symbol_resolver::ClassifierMiss::Unresolved(segment)) => self
                .record_unresolved_reference_at(
                    diagnostic_scope.owner,
                    diagnostic_scope.source,
                    span,
                    &segment,
                ),
            None => self.record_unresolved_reference_at(
                diagnostic_scope.owner,
                diagnostic_scope.source,
                span,
                spelling,
            ),
        }
    }

    /// The names the written type expression `expression`, resolved to `resolved`, spells.
    pub(in crate::resolve) fn written_type_parameter_names(
        &self,
        graph: &crate::fir::SignatureGraph,
        expression: crate::fir::SigExprId,
        resolved: Ty,
    ) -> Option<crate::ir::CastParameterNames> {
        let (written, scope) = graph.written_type_site(expression)?;
        let names = self.headers.function_type_parameter_names(scope.source);
        let named: crate::fx_hash::HashMap<_, Box<str>> =
            names.map(|(at, name)| (at, name.into())).collect();
        let alias_at = |reference: &crate::ast::TypeRef| {
            let binding =
                self.qualified_type_scoped_classifier_binding(scope, &reference.name, true);
            let alias = binding.0?.selected.alias?;
            Some(crate::ir::SelectedAliasShape {
                formals: alias.formals,
                expansion: alias.expansion,
                spelling: alias.expansion_spelling,
            })
        };
        let source = crate::ir::WrittenNameSource {
            name_at: &|at| named.get(&at).cloned(),
            alias_at: &alias_at,
        };
        Some(crate::ir::CastParameterNames::of_written(
            &written, resolved, &source,
        ))
    }
}
