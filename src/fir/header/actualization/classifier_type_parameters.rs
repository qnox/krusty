//! Whether an `actual` classifier declares the type parameters the `expect` it implements does:
//! as many, and with the same declaration-site variances.
//!
//! The reference compiler compares an `expect` class with the CLASS its `actual` stands for, so an
//! `actual typealias` answers with its target's arity, not its own. A target that is not a class
//! of this module or a published dependency class proves nothing either way.

use super::*;

/// The declaration-site variance of each type parameter a classifier or an `actual typealias`
/// stands for, when the header pass can state them.
fn type_parameter_variances(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    declaration: DeclarationId,
) -> Option<Vec<crate::types::TypeVariance>> {
    // An alias of an alias stands for the class at the end of the chain. A chain longer than the
    // module's aliases is a cycle, which stands for no class.
    let mut current = declaration;
    for _ in 0..=headers.stubs.len() {
        match headers.syntax.declaration(current)?.kind {
            HeaderDeclarationKind::Classifier {
                type_parameters, ..
            } => {
                return Some(
                    headers
                        .syntax
                        .type_parameters(type_parameters)
                        .iter()
                        .map(|parameter| {
                            if parameter.flags.is_in() {
                                crate::types::TypeVariance::In
                            } else if parameter.flags.is_out() {
                                crate::types::TypeVariance::Out
                            } else {
                                crate::types::TypeVariance::Invariant
                            }
                        })
                        .collect(),
                )
            }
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
                    None => return bindings.dependency_target_variances(current),
                }
            }
            _ => return None,
        }
    }
    None
}

/// `Err` when both classifiers' type parameters are known and the counts or the declaration-site
/// variances differ. The count is the reference compiler's first check, so it names a pair that
/// differs in both.
pub(super) fn type_parameter_mismatch(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    expect: DeclarationId,
    candidate: DeclarationId,
) -> Result<(), ShapeMismatch> {
    let (Some(expected), Some(actual)) = (
        type_parameter_variances(headers, bindings, expect),
        type_parameter_variances(headers, bindings, candidate),
    ) else {
        return Ok(());
    };
    if expected.len() != actual.len() {
        Err(ShapeMismatch::TypeParameterCount)
    } else if expected != actual {
        Err(ShapeMismatch::TypeParameterVariance)
    } else {
        Ok(())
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
        [candidate] if type_parameter_mismatch(headers, bindings, expect, *candidate).is_err() => {
            Some(*candidate)
        }
        _ => None,
    }
}
