//! A paired classifier needs a source signature when its header refers to an actualized alias.

use super::*;

pub(super) fn with_nominal_aliases(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    pairs: &[ActualizedDeclarationPair],
    aliases: impl IntoIterator<Item = crate::types::TypeName>,
) -> crate::fx_hash::HashSet<DeclarationId> {
    let aliases = aliases.into_iter().collect::<crate::fx_hash::HashSet<_>>();
    if aliases.is_empty() {
        return Default::default();
    }
    pairs
        .iter()
        .filter_map(|pair| {
            let anchor = headers.declarations.anchor(pair.expect)?;
            let root = std::iter::successors(Some(pair.expect), |&declaration| {
                headers.declarations.anchor(declaration)?.owner
            })
            .last()?;
            if headers.stub(root)?.kind != DeclarationKind::Classifier {
                return None;
            }
            let mut types = headers.syntax.declaration_type_roots(pair.expect);
            while let Some(id) = types.pop() {
                if bindings
                    .type_classifier(anchor.source, id)
                    .is_some_and(|classifier| aliases.contains(&classifier))
                {
                    return Some(root);
                }
                match headers.syntax.ty(id)?.kind {
                    HeaderTypeKind::Classifier {
                        detail,
                        abbreviated_argument,
                    } => {
                        types.extend(
                            headers
                                .syntax
                                .type_operands(headers.syntax.classifier_type(detail)?.arguments),
                        );
                        types.extend(abbreviated_argument);
                    }
                    HeaderTypeKind::Function {
                        parameters, result, ..
                    } => {
                        types.extend(headers.syntax.type_operands(parameters));
                        types.extend(result);
                    }
                }
            }
            None
        })
        .collect()
}
