//! Whether an `actual` classifier declares as many type parameters as the `expect` it implements.
//!
//! The reference compiler compares an `expect` class with the CLASS its `actual` stands for, so an
//! `actual typealias` answers with its target's arity, not its own. A target that is not a class
//! of this module or a published dependency class proves nothing either way.

use super::*;

/// The number of type parameters a classifier or an `actual typealias` stands for, when the header
/// pass can state it.
fn type_parameter_count(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    declaration: DeclarationId,
) -> Option<usize> {
    // An alias of an alias stands for the class at the end of the chain. A chain longer than the
    // module's aliases is a cycle, which stands for no class.
    let mut current = declaration;
    for _ in 0..=headers.stubs.len() {
        match headers.syntax.declaration(current)?.kind {
            HeaderDeclarationKind::Classifier {
                type_parameters, ..
            } => return Some(headers.syntax.type_parameters(type_parameters).len()),
            HeaderDeclarationKind::TypeAlias { target, .. } => {
                let source = headers.declarations.anchor(current)?.source;
                let target = bindings.type_classifier(source, target)?;
                let in_module = headers.stubs.iter().find(|stub| {
                    matches!(
                        stub.kind,
                        DeclarationKind::Classifier | DeclarationKind::TypeAlias
                    ) && bindings.declaration_classifier(stub.id) == Some(target)
                });
                match in_module {
                    Some(next) => current = next.id,
                    None => return bindings.dependency_target_arity(current),
                }
            }
            _ => return None,
        }
    }
    None
}

/// `Err(TypeParameterCount)` when both counts are known and differ.
pub(super) fn type_parameter_count_mismatch(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    expect: DeclarationId,
    candidate: DeclarationId,
) -> Result<(), ShapeMismatch> {
    match (
        type_parameter_count(headers, bindings, expect),
        type_parameter_count(headers, bindings, candidate),
    ) {
        (Some(expected), Some(actual)) if expected != actual => {
            Err(ShapeMismatch::TypeParameterCount)
        }
        _ => Ok(()),
    }
}

/// The one candidate that is `expect`'s counterpart in everything but its type-parameter count.
/// Its nested classifiers are still compared with `expect`'s, as the reference compiler does.
pub(super) fn incompatible_counterpart(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    expect: DeclarationId,
    candidates: &[DeclarationId],
) -> Option<DeclarationId> {
    match candidates {
        [candidate]
            if type_parameter_count_mismatch(headers, bindings, expect, *candidate).is_err() =>
        {
            Some(*candidate)
        }
        _ => None,
    }
}
