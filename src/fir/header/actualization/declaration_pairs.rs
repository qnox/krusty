//! Visibility and source modifiers of matched expect and actual declarations.

use super::*;

/// Retain the expect classifier's own members when the actual realizes one through another
/// classifier. The implementation's owner is an actual-side hierarchy detail and may be
/// invisible from the common fragment that uses the expect signature.
pub(super) fn with_inherited_actual_members(
    headers: &StreamedHeaderModule,
    pairs: &[ActualizedDeclarationPair],
) -> crate::fx_hash::HashSet<DeclarationId> {
    let implementations = pairs
        .iter()
        .map(|pair| (pair.expect, pair.actual))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    pairs
        .iter()
        .filter_map(|pair| {
            let owner = headers.declarations.anchor(pair.expect)?.owner?;
            let actual_owner = headers.declarations.anchor(pair.actual)?.owner?;
            if *implementations.get(&owner)? == actual_owner {
                return None;
            }
            let root = std::iter::successors(Some(owner), |&declaration| {
                headers.declarations.anchor(declaration)?.owner
            })
            .last()?;
            (headers.stub(root)?.kind == DeclarationKind::Classifier).then_some(root)
        })
        .collect()
}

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

pub(super) fn unmarked_actuals(
    headers: &StreamedHeaderModule,
    pairs: &[ActualizedDeclarationPair],
) -> Vec<DeclarationId> {
    // Only a TOP-LEVEL implementation can be reported this way: the `actual` a member writes is
    // recorded on the member itself, which compact headers do not carry a flag for, so a member
    // pair says nothing about its modifier here.
    pairs
        .iter()
        .filter(|pair| {
            headers
                .declarations
                .anchor(pair.actual)
                .is_some_and(|anchor| anchor.owner.is_none())
                && headers
                    .stubs
                    .iter()
                    .find(|stub| stub.id == pair.actual)
                    .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ACTUAL))
        })
        .map(|pair| pair.actual)
        .collect()
}
