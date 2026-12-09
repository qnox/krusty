//! The parameter names a written type gives its function types, for the cast message.

use super::ProductionSignatureSemantics;
use crate::fir::{SigExprId, SignatureGraph};
use crate::ir::{CastParameterNames, SelectedAliasShape, WrittenNameSource};

impl ProductionSignatureSemantics<'_> {
    /// The names the written type expression `expression`, resolved to `resolved`, spells.
    pub(super) fn written_type_parameter_names(
        &self,
        graph: &SignatureGraph,
        expression: SigExprId,
        resolved: crate::types::Ty,
    ) -> Option<CastParameterNames> {
        let (written, scope) = graph.written_type_site(expression)?;
        let names = self.headers.function_type_parameter_names(scope.source);
        let named: crate::fx_hash::HashMap<_, Box<str>> =
            names.map(|(at, name)| (at, name.into())).collect();
        let alias_at = |reference: &crate::ast::TypeRef| {
            let binding =
                self.qualified_type_scoped_classifier_binding(scope, &reference.name, true);
            let alias = binding.0?.selected.alias?;
            Some(SelectedAliasShape {
                formals: alias.formals,
                expansion: alias.expansion,
                spelling: alias.expansion_spelling,
            })
        };
        let source = WrittenNameSource {
            name_at: &|at| named.get(&at).cloned(),
            alias_at: &alias_at,
        };
        Some(CastParameterNames::of_written(&written, resolved, &source))
    }
}
