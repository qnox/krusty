//! Source-coordinate ownership across the streaming frontend boundary.
//!
//! Most parser coordinates are temporary and disappear before Pass 2. Callable signature
//! origins, a package function's and a member function's, are the narrow exception: common IR carries them so a target can locate a diagnostic
//! after representation has selected a physical declaration.

use crate::fx_hash::HashMap;

use super::{DeclarationId, ResolvedModuleIndex};
use crate::diag::Span;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct CallableSourceOrigins {
    signatures: HashMap<DeclarationId, Span>,
    /// Each value parameter's whole source range, in declaration order.
    parameters: HashMap<DeclarationId, Box<[Span]>>,
}

impl CallableSourceOrigins {
    pub(super) fn storage_payload_bytes(&self) -> usize {
        self.signatures.len() * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<Span>())
            + self
                .parameters
                .values()
                .map(|spans| {
                    std::mem::size_of::<DeclarationId>() + std::mem::size_of_val::<[Span]>(spans)
                })
                .sum::<usize>()
    }
}

impl ResolvedModuleIndex {
    /// Same-pass source coordinate used only while checking retained inline/default fragments.
    /// Production finalization destroys this sidecar before Pass 2 starts.
    pub(crate) fn declaration_range(&self, declaration: DeclarationId) -> Option<Span> {
        self.temporary_declaration_range(declaration)
    }

    /// Publishes the signature origin and each parameter's whole source range of the callable
    /// `declaration` from its retained header, and returns the signature span. A declaration that
    /// is not a callable publishes nothing.
    pub(crate) fn publish_callable_origin(
        &mut self,
        headers: &super::StreamedHeaderModule,
        declaration: DeclarationId,
    ) -> Option<Span> {
        let header = headers.syntax.declaration(declaration)?;
        let super::HeaderDeclarationKind::Callable {
            signature_start,
            signature_end,
            parameters,
            ..
        } = header.kind
        else {
            return None;
        };
        let signature = Span::new(signature_start, signature_end);
        self.publish_callable_signature_span(declaration, signature);
        self.publish_callable_parameter_spans(
            declaration,
            headers
                .syntax
                .parameters(parameters)
                .iter()
                .map(|parameter| parameter.declaration_span)
                .collect(),
        );
        Some(signature)
    }

    /// A callable's signature origin: the span starting at its `fun` keyword.
    pub(crate) fn publish_callable_signature_span(
        &mut self,
        declaration: DeclarationId,
        span: Span,
    ) {
        let replaced = self.callable_origins.signatures.insert(declaration, span);
        assert!(
            replaced.is_none(),
            "a callable signature origin may be published only once"
        );
    }

    /// A callable's parameters' source ranges, each the whole parameter as written.
    pub(crate) fn publish_callable_parameter_spans(
        &mut self,
        declaration: DeclarationId,
        spans: Box<[Span]>,
    ) {
        let replaced = self.callable_origins.parameters.insert(declaration, spans);
        assert!(
            replaced.is_none(),
            "a callable's parameter origins may be published only once"
        );
    }

    pub(crate) fn callable_parameter_spans(&self, declaration: DeclarationId) -> Option<&[Span]> {
        self.callable_origins
            .parameters
            .get(&declaration)
            .map(|spans| &**spans)
    }

    pub(crate) fn callable_signature_span(&self, declaration: DeclarationId) -> Option<Span> {
        self.callable_origins.signatures.get(&declaration).copied()
    }

    pub(crate) fn release_source_coordinates(&mut self) {
        self.release_temporary_source_coordinates();
    }

    pub fn retains_source_coordinates(&self) -> bool {
        self.retains_temporary_source_coordinates()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_function_origin_round_trips_by_stable_declaration() {
        let mut index = ResolvedModuleIndex::default();
        let declaration = DeclarationId::from_raw(7);
        let span = Span::new(11, 29);

        index.publish_callable_signature_span(declaration, span);

        assert_eq!(index.callable_signature_span(declaration), Some(span));
        assert_eq!(
            index.callable_signature_span(DeclarationId::from_raw(8)),
            None
        );
    }
}
