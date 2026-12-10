//! Structural site ownership for compact signature type resolution.

use super::*;
use crate::resolve::type_spellings::ResolvedTypeSpelling;

impl ProductionSignatureSemantics<'_> {
    /// Resolve one written occurrence, then publish the selected binding and semantic result at
    /// its stable declaration site. Recursive lookup receives structural child sites from this
    /// module; lookup itself never reconstructs a publication site from spelling.
    pub(super) fn signature_type_ref_at_with_site(
        &self,
        scope: crate::fir::SignatureScope,
        lexical: &super::super::CheckerScope<'_>,
        reference: &TypeRef,
        include_scope_owner_body: bool,
        selected_site: Option<SelectedTypeSite>,
    ) -> Option<Ty> {
        let resolved = self.signature_type_ref_at_impl(
            scope,
            lexical,
            reference,
            include_scope_owner_body,
            selected_site,
        )?;
        self.record_type_spelling_projection(selected_site, resolved);
        Some(resolved)
    }

    /// A receiver written with a type alias carries the DSL markers from that alias and the
    /// aliases it expands through. Use the already-selected receiver alias, so a nearby ordinary
    /// classifier or a shadowed alias cannot acquire the markers.
    pub(super) fn record_function_alias_receiver_markers(
        &self,
        scope: crate::fir::SignatureScope,
        reference: &TypeRef,
        site: Option<SelectedTypeSite>,
        function: Ty,
    ) -> Ty {
        if self.table.source_alias_annotations.is_empty() {
            return function;
        }
        let TyKind::Fun(signature) = function.kind() else {
            return function;
        };
        if !signature.has_receiver {
            return function;
        }
        let Some(receiver) = reference.fun_params.get(signature.context_count) else {
            return function;
        };
        let Some(site) = self.selected_type_child(site, reference, receiver) else {
            return function;
        };
        let facts = &self.selected_types;
        let binding = site
            .syntax
            .and_then(|id| facts.spelling(id))
            .or_else(|| site.graph_syntax.and_then(|id| facts.graph_spelling(id)))
            .or_else(|| site.application.and_then(|id| facts.application(id)))
            .or_else(|| {
                site.local_template
                    .and_then(|id| facts.local_template_node(id))
            });
        let Some(alias) = binding.and_then(|binding| binding.alias) else {
            return function;
        };
        self.with_resolver(scope, |resolver| {
            Some(crate::resolve::dsl_markers::with_alias_receiver_markers(
                function, self.table, alias, resolver,
            ))
        })
        .unwrap_or(function)
    }

    pub(super) fn record_type_spelling_binding(
        &self,
        site: Option<SelectedTypeSite>,
        binding: ResolvedTypeSpelling,
    ) {
        self.update_type_spellings(site, |_| binding);
    }

    pub(super) fn record_type_spelling_projection(
        &self,
        site: Option<SelectedTypeSite>,
        resolved: Ty,
    ) {
        self.update_type_spellings(site, |prior| ResolvedTypeSpelling {
            resolved: Some(resolved),
            ..prior.unwrap_or_default()
        });
    }

    fn update_type_spellings(
        &self,
        site: Option<SelectedTypeSite>,
        update: impl Fn(Option<ResolvedTypeSpelling>) -> ResolvedTypeSpelling,
    ) {
        let Some(site) = site else { return };
        let facts = &self.selected_types;
        if let Some(id) = site.syntax {
            facts.record_spelling(id, update(facts.spelling(id)));
        }
        if let Some(id) = site.graph_syntax {
            facts.record_graph_spelling(id, update(facts.graph_spelling(id)));
        }
        if let Some(id) = site.application {
            facts.record_application(id, update(facts.application(id)));
        }
        if let Some(id) = site.local_template {
            facts.record_local_template_node(id, update(facts.local_template_node(id)));
        }
    }

    pub(super) fn signature_type_ref(
        &self,
        scope: crate::fir::SignatureScope,
        lexical: &super::super::CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Option<Ty> {
        self.signature_type_ref_at(scope, lexical, reference, true)
    }

    pub(super) fn unresolved_signature_type_ref<'a>(
        &self,
        scope: crate::fir::SignatureScope,
        lexical: &super::super::CheckerScope<'_>,
        reference: &'a TypeRef,
        include_scope_owner_body: bool,
    ) -> &'a TypeRef {
        let nested = reference
            .fun_params
            .iter()
            .chain(reference.arg.iter().map(|argument| &**argument))
            .chain(reference.targs.iter());
        for component in nested {
            if self
                .signature_type_ref_at(scope, lexical, component, include_scope_owner_body)
                .is_none()
            {
                return self.unresolved_signature_type_ref(
                    scope,
                    lexical,
                    component,
                    include_scope_owner_body,
                );
            }
        }
        reference
    }

    pub(super) fn signature_type_ref_at(
        &self,
        scope: crate::fir::SignatureScope,
        lexical: &super::super::CheckerScope<'_>,
        reference: &TypeRef,
        include_scope_owner_body: bool,
    ) -> Option<Ty> {
        self.signature_type_ref_at_with_site(
            scope,
            lexical,
            reference,
            include_scope_owner_body,
            None,
        )
    }

    pub(super) fn selected_type_child(
        &self,
        site: Option<SelectedTypeSite>,
        reference: &TypeRef,
        child: &TypeRef,
    ) -> Option<SelectedTypeSite> {
        let site = site?;
        if !site.project_children {
            return None;
        }
        let ty = self.headers.syntax.ty(site.syntax?)?;
        let syntax = match ty.kind {
            crate::fir::HeaderTypeKind::Classifier {
                detail,
                abbreviated_argument,
            } => {
                if let Some(index) = reference
                    .targs
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, child))
                {
                    let detail = self.headers.syntax.classifier_type(detail)?;
                    *self
                        .headers
                        .syntax
                        .type_operands(detail.arguments)
                        .get(index)?
                } else if reference
                    .arg
                    .as_deref()
                    .is_some_and(|candidate| std::ptr::eq(candidate, child))
                {
                    abbreviated_argument?
                } else {
                    return None;
                }
            }
            crate::fir::HeaderTypeKind::Function {
                parameters, result, ..
            } => {
                if let Some(index) = reference
                    .fun_params
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, child))
                {
                    *self.headers.syntax.type_operands(parameters).get(index)?
                } else if reference
                    .arg
                    .as_deref()
                    .is_some_and(|candidate| std::ptr::eq(candidate, child))
                {
                    result?
                } else {
                    return None;
                }
            }
        };
        Some(SelectedTypeSite {
            syntax: Some(syntax),
            graph_syntax: None,
            application: None,
            local_template: None,
            abbreviation_origin: None,
            project_children: true,
        })
    }

    /// Report a type reference that bound to no single classifier: kotlinc lists the equally
    /// visible classifiers of an ambiguous name, and names the unbound segment otherwise.
    pub(super) fn record_failed_type_reference(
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
                    Some(super::super::ambiguous_classifier_message(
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
    pub(super) fn written_type_parameter_names(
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
