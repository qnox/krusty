//! Which written type parameters of a callable carry `@kotlin.internal.OnlyInputTypes`.
//!
//! The annotation spelling is bound once, in the declaration's own signature scope, to its
//! qualified identity; the flag is that identity's comparison, never a spelling check.

use super::*;
use crate::fir::{DeclarationStub, HeaderDeclarationKind, SignatureScope};

impl SymbolTable {
    /// Keeps the annotations written on declaration type parameters, by source file and the start
    /// of the owning declaration's signature, for signature publication.
    pub(crate) fn record_type_parameter_annotations(&mut self, files: &[crate::ast::File]) {
        for (index, file) in files.iter().enumerate() {
            for (start, parameters) in &file.declaration_type_parameter_annotations {
                self.type_parameter_annotations
                    .insert((index as u32, *start), parameters.clone());
            }
        }
    }

    /// Keeps the `@OnlyInputTypes` type parameters the finalized index published, by declaration.
    pub(in crate::resolve) fn record_only_input_type_parameters(
        &mut self,
        index: &crate::fir::ResolvedModuleIndex,
    ) {
        self.only_input_type_formals.clear();
        for (declaration, name) in index.only_input_type_parameters() {
            self.only_input_type_formals
                .entry(declaration)
                .or_default()
                .push(name);
        }
    }

    /// The type-parameter identities of `declaration` carrying `@OnlyInputTypes`.
    pub(crate) fn only_input_type_formals(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> &[String] {
        declaration
            .and_then(|declaration| self.only_input_type_formals.get(&declaration))
            .map_or(&[], Vec::as_slice)
    }

    /// The flag of each name in `declared_names`, in order. `bind` binds an annotation spelling in
    /// a declaration's signature scope to its qualified identity.
    pub(in crate::resolve) fn only_input_type_flags(
        &self,
        stub: &DeclarationStub,
        kind: &HeaderDeclarationKind,
        declaration_start: u32,
        declared_names: &[String],
        bind: &dyn Fn(SignatureScope, &str) -> Option<TypeName>,
    ) -> Vec<bool> {
        let annotated = matches!(kind, HeaderDeclarationKind::Callable { .. })
            .then(|| {
                self.type_parameter_annotations
                    .get(&(stub.source.raw(), declaration_start))
            })
            .flatten();
        let scope = SignatureScope {
            owner: stub.id,
            source: stub.source,
        };
        declared_names
            .iter()
            .map(|name| {
                annotated.is_some_and(|parameters| {
                    parameters
                        .iter()
                        .filter(|parameter| parameter.name == *name)
                        .flat_map(|parameter| &parameter.annotations)
                        .any(|annotation| {
                            bind(scope, &annotation.name).is_some_and(|identity| {
                                identity.matches("kotlin/internal/OnlyInputTypes")
                            })
                        })
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
