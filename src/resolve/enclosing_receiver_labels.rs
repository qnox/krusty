//! The receiver labels of the classes enclosing a declaration.

use super::*;

/// Build receiver labels for one or more semantic enclosing-class roots. `roots` is nearest-first;
/// each root's `inner_of` chain is expanded through the same path, deduplicated, then returned
/// outermost-first. Ordinary inner classes and structurally owned anonymous objects feed this helper
/// different roots but share the graph traversal and label construction policy.
pub(super) fn enclosing_receiver_labels(
    symbols: &SymbolTable,
    roots: impl IntoIterator<Item = TypeName>,
) -> Vec<ReceiverLabel> {
    let mut owners = Vec::new();
    for root in roots {
        let mut current = Some(root);
        while let Some(internal) = current {
            if owners.contains(&internal) {
                break;
            }
            owners.push(internal);
            current = symbols
                .class_by_type_name(internal)
                .and_then(ClassSig::inner_of_name);
        }
    }
    owners
        .into_iter()
        .rev()
        .filter_map(|internal| {
            let signature = symbols.class_by_type_name(internal)?;
            let declaration = symbols
                .class_simple_name(internal)
                .unwrap_or_else(|| "<anonymous>".to_string());
            Some((
                class_declaration_label(&declaration).to_string(),
                Ty::obj_args_name(
                    signature.internal_name(),
                    &signature
                        .type_params
                        .iter()
                        .zip(signature.type_param_bounds.iter())
                        .chain(
                            signature
                                .captured_type_parameters
                                .type_params
                                .iter()
                                .zip(signature.captured_type_parameters.type_param_bounds.iter()),
                        )
                        .map(|(name, bound)| Ty::ty_param(name, *bound))
                        .collect::<Vec<_>>(),
                ),
                true,
                None,
            ))
        })
        .collect()
}
