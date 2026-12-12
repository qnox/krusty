//! The source range of each parameter of a streamed callable, which a plugin keys it by.

use super::*;

impl StreamedHeaderModule {
    /// The whole source range of each parameter of the callable `declaration`, in declaration
    /// order, which a plugin keys the parameter by.
    pub(crate) fn callable_parameter_spans(
        &self,
        declaration: DeclarationId,
    ) -> Option<Box<[Span]>> {
        let HeaderDeclarationKind::Callable { parameters, .. } =
            self.syntax.declaration(declaration)?.kind
        else {
            return None;
        };
        Some(
            self.syntax
                .parameters(parameters)
                .iter()
                .map(|parameter| parameter.declaration_span)
                .collect(),
        )
    }
}
