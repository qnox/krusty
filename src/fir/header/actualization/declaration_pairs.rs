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
    // A top-level implementation, or a constructor of an `actual` classifier, that answers an
    // `expect` without writing `actual`. A constructor of a classifier that did not itself write
    // `actual` (the target of an `actual typealias`) is that classifier's own and claims nothing.
    let writes_actual = |declaration: DeclarationId| {
        headers
            .stub(declaration)
            .is_some_and(|stub| stub.flags.has(DeclarationFlags::ACTUAL))
    };
    let is_value_or_inline_class = |owner| {
        headers.stub(owner).is_some_and(|stub| {
            stub.flags.has(DeclarationFlags::VALUE_KEYWORD)
                || stub.flags.has(DeclarationFlags::VALUE)
        })
    };
    pairs
        .iter()
        .filter(|pair| {
            let Some(anchor) = headers.declarations.anchor(pair.actual) else {
                return false;
            };
            match (anchor.owner, anchor.kind) {
                (None, _) => headers
                    .stub(pair.actual)
                    .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ACTUAL)),
                (Some(owner), DeclarationKind::Constructor) => {
                    // An annotation or value class's primary constructor is its parameter list:
                    // kotlinc reports a missing `actual` on each parameter property instead, and
                    // an annotation constructor pairs with an `expect` of another parameter count.
                    writes_actual(owner)
                        && !is_value_or_inline_class(owner)
                        && headers
                            .stub(owner)
                            .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ANNOTATION_CLASS))
                        && headers
                            .stub(pair.actual)
                            .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ACTUAL))
                }
                // A function or property of an `actual` class that answers an `expect` member
                // without writing `actual`. A member of a classifier that did not itself write
                // `actual` (the target of an `actual typealias`) is that classifier's own.
                // A value class's only parameter property answers the expect's own, which kotlinc
                // does not ask to be marked.
                (Some(owner), DeclarationKind::Function | DeclarationKind::Property) => {
                    let is_value_parameter = headers
                        .stub(pair.actual)
                        .is_some_and(|stub| stub.flags.has(DeclarationFlags::PROPERTY_PARAMETER))
                        && is_value_or_inline_class(owner);
                    !is_value_parameter
                        && writes_actual(owner)
                        && headers
                            .stub(pair.actual)
                            .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ACTUAL))
                }
                (Some(_), _) => false,
            }
        })
        .map(|pair| pair.actual)
        .collect()
}
