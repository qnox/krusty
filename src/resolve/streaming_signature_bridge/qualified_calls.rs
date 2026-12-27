//! Package-qualified callable selection for compact signature evaluation.
//!
//! Qualification changes the resolver's package scope, but not overload selection, argument
//! mapping, generic inference, or postponed-argument shaping. Those decisions stay in the shared
//! resolver and call-signature operations used by ordinary frontend checking.

use super::postponed_argument_mapping::CallExpectationMatch;
use super::*;
use crate::resolve::selected_result_aliases::SelectionInputs;
use crate::resolve::selected_result_publication::{
    whole_array_arguments, CompactSelectedResultPublication, SelectedSignature,
};

impl ProductionSignatureSemantics<'_> {
    fn qualified_package(
        &self,
        source_id: crate::fir::SourceFileId,
        qualifier: &str,
        module: &crate::module_symbols::ModuleSymbols<'_>,
    ) -> Result<crate::types::TypeName, crate::fir::DiagnosticId> {
        let source = crate::symbol_source::CompositeSource::new(vec![
            module as &dyn crate::symbol_source::SymbolSource,
            self.table.libraries_for_source(source_id) as &dyn crate::symbol_source::SymbolSource,
        ]);
        let super::super::ResolvedQualifier::Package(package) =
            super::super::qualifier_path(qualifier, &source, None).map_err(|_| Self::failure())?
        else {
            return Err(Self::failure());
        };
        Ok(package)
    }

    /// Run `select` with a resolver whose top-level scope is the package `qualifier` names, as
    /// seen from `scope`'s file.
    pub(super) fn with_qualified_package_resolver<T>(
        &self,
        scope: crate::fir::SignatureScope,
        qualifier: &str,
        select: impl FnOnce(
            crate::types::TypeName,
            &crate::symbol_resolver::SymbolResolver<'_>,
        ) -> Result<T, crate::fir::DiagnosticId>,
    ) -> Result<T, crate::fir::DiagnosticId> {
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let package = self.qualified_package(scope.source, qualifier, &module)?;
        let packages = [package];
        let access_package = self
            .headers
            .sources
            .get(scope.source)
            .ok_or_else(Self::failure)?
            .package;
        let resolver = crate::symbol_resolver::SymbolResolver::new_scoped_with_module(
            self.table.libraries_for_source(scope.source),
            &module,
            &packages,
        )
        .with_access_context(access_package, scope.source.raw(), Vec::new())
        .with_visibility_suppression(self.scope_suppresses_visibility(scope));
        select(package, &resolver)
    }

    pub(super) fn select_qualified_package_call(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        spelling: &str,
        call: &super::classifier_associated::AssociatedSignatureArguments<'_, '_>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let super::classifier_associated::AssociatedSignatureArguments {
            arguments,
            type_arguments,
            trailing_lambda,
            ..
        } = *call;
        let (qualifier, name) = spelling.rsplit_once('.').ok_or_else(Self::failure)?;
        self.with_qualified_package_resolver(scope, qualifier, |package, resolver| {
        let candidates = self.implicit_context_candidates(
            scope,
            resolver.accessible_top_level_candidates(name),
        );
        let (selected_arguments, selected_argument_types) =
            Self::mapped_call_arguments(&candidates, arguments, trailing_lambda)
                .ok_or_else(Self::failure)?;
        crate::trace_compiler!(
            "signature",
            "qualified package candidates spelling={spelling} shapes={:?} arguments={selected_arguments:?}",
            candidates
                .iter()
                .map(|candidate| (
                    candidate.semantic_params().into_owned(),
                    candidate.context_count,
                    candidate.call_sig.required,
                    candidate.call_sig.param_defaults,
                ))
                .collect::<Vec<_>>(),
        );
        let type_arguments = type_arguments
            .iter()
            .map(|argument| argument.get())
            .collect::<Vec<_>>();
        let (selected, callable) = resolver
            .select_top_level_function_candidates(
                name,
                candidates,
                &selected_arguments,
                &type_arguments,
            )
            .ok_or_else(Self::failure)?;
        let publication = CompactSelectedResultPublication::callable(
            &callable,
            SelectedSignature::of_call(&selected, &callable),
            Self::selected_argument_parameters(&selected, arguments, trailing_lambda),
            whole_array_arguments(arguments),
            type_arguments.as_slice().into(),
        );
        let inputs = SelectionInputs::new(None, &selected_argument_types);
        if let Some(source) = selected.source_key {
            if let Some(signature) =
                self.demanded_source_signature(selected.stable_declaration, demand)?
            {
                let result = self.apply_demanded_source_callable(
                    scope,
                    source,
                    super::demanded_source_call::DemandedSourceCall::with_mapped_arguments(
                        None,
                        &signature,
                        &selected_argument_types,
                        &type_arguments,
                        None,
                    ),
                )?;
                self.record_source_selected_publication(
                    origin,
                    publication,
                    &signature,
                    result,
                    inputs,
                );
                return Ok(result);
            }
        }
        self.record_selected_result_publication(origin, publication, inputs);
        crate::trace_compiler!(
            "signature",
            "qualified package call selected spelling={spelling} package={:?} result={:?}",
            package,
            callable.ret,
        );
        crate::fir::ResolvedTy::new(callable.ret).map_err(|_| Self::failure())
        })
    }

    pub(super) fn qualified_package_call_argument_expectations(
        &self,
        scope: crate::fir::SignatureScope,
        spelling: &str,
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        type_arguments: &[crate::fir::ResolvedTy],
        trailing_lambda: bool,
        refresh_typed_postponed: bool,
    ) -> CallExpectationMatch {
        let Some((qualifier, name)) = spelling.rsplit_once('.') else {
            return CallExpectationMatch::Absent;
        };
        self.with_qualified_package_resolver(scope, qualifier, |_, resolver| {
            let argument_names = Self::probe_argument_names(arguments);
            // Postponed arguments cannot decide applicability yet; the overloads their shape
            // already excludes must not make the remaining one ambiguous.
            let candidates = Self::structurally_applicable_call_candidates(
                self.implicit_context_candidates(
                    scope,
                    resolver.accessible_top_level_candidates(name),
                ),
                &argument_names,
                arguments.len(),
                trailing_lambda,
            );
            if candidates.is_empty() {
                return Ok(CallExpectationMatch::Absent);
            }
            let shaped = Self::probe_call_arguments(&candidates, arguments, trailing_lambda)
                .and_then(|(kinds, _)| {
                    let type_args: Vec<_> = type_arguments.iter().map(|a| a.get()).collect();
                    let selected = resolver
                        .select_top_level_function_candidates(
                            name,
                            candidates.clone(),
                            &kinds,
                            &type_args,
                        )
                        .map(|(selected, _)| selected)
                        .or_else(|| match candidates.as_slice() {
                            [only] => Some(only.clone()),
                            [] | [_, _, ..] => None,
                        })?;
                    let params = crate::symbol_resolver::specialized_function_params(
                        &selected, &kinds, &type_args,
                    );
                    let parameters =
                        crate::resolve::signature_call_expectations::functional_parameter_shapes(
                            resolver, &selected, params,
                        );
                    let inlined =
                        crate::resolve::signature_call_expectations::candidate_inlined_parameters(
                            &selected,
                            parameters.len(),
                        );
                    crate::resolve::signature_call_expectations::postponed_call_expectations(
                        arguments,
                        &parameters,
                        &selected.call_sig,
                        &inlined,
                        trailing_lambda,
                        refresh_typed_postponed,
                    )
                });
            Ok(CallExpectationMatch::Matched(shaped.map_or_else(
                || crate::fir::SigCallArgumentProbe::unshaped(arguments, Self::failure),
                Ok,
            )))
        })
        .unwrap_or(CallExpectationMatch::Absent)
    }
}
