//! Written type operands whose meaning depends on the surrounding expression: the bare target of
//! a runtime type check or cast, and a nested classifier spelled against its expected type.

use super::*;
use crate::fir::SignatureSemantics as _;

impl ProductionSignatureSemantics<'_> {
    pub(super) fn runtime_type_operand(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        syntax: crate::fir::HeaderTypeId,
        operand: &mut dyn FnMut() -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId>,
        graph: &crate::fir::SignatureGraph,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let mut reference = graph.transient_type_ref(syntax).ok_or_else(Self::failure)?;
        reference.flags = reference.flags.with_bare_runtime_operand(true);
        let site = SelectedTypeSite::graph(graph.written_type_id(syntax), origin);
        let written =
            self.resolve_signature_type_reference_at(scope, scope, &reference, true, Some(site))?;
        self.record_type_spelling_projection(Some(site), written);
        if !self.project_graph_type_spelling_sites(graph, syntax, written) {
            return Err(Self::failure());
        }
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        if !crate::symbol_resolver::cast_target_takes_operand_arguments(&source, written) {
            return crate::fir::ResolvedTy::new(written).map_err(|_| Self::failure());
        }
        let operand = operand()?;
        let applied = crate::symbol_resolver::cast_target_with_operand_arguments(
            &source,
            operand.get(),
            written,
        );
        crate::fir::ResolvedTy::new(applied).map_err(|_| Self::failure())
    }

    pub(super) fn contextual_type(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        syntax: crate::fir::HeaderTypeId,
        expected: crate::fir::ResolvedTy,
        graph: &crate::fir::SignatureGraph,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        if let Ok(resolved) = self.resolve_type(scope, origin, syntax, graph) {
            return Ok(resolved);
        }
        let reference = graph.transient_type_ref(syntax).ok_or_else(Self::failure)?;
        if reference.name.contains(['.', '/', '$'])
            || !reference.targs.is_empty()
            || reference.arg.is_some()
            || !reference.fun_params.is_empty()
        {
            return Err(Self::failure());
        }
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let crate::symbol_resolver::InheritedNestedClassifier::Found(classifier) =
            crate::resolve::context_sensitive_resolution::expected_nested_classifier(
                &source,
                expected.get(),
                &reference.name,
            )
        else {
            return Err(Self::failure());
        };
        let contextual = crate::symbol_resolver::apply_subtype_arguments_from_supertype(
            &source,
            Ty::obj_name(classifier),
            expected.get(),
        );
        let contextual = if reference.nullable() {
            Ty::nullable(contextual)
        } else {
            contextual
        };
        crate::fir::ResolvedTy::new(contextual).map_err(|_| Self::failure())
    }
}
