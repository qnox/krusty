//! The declarations each member overrides, frozen on the member.

use super::{function_declaration_identity, FunctionSet, OverrideEdges};
use crate::symbol_source::SymbolSource;

/// Freeze on each declaration the exact identities of the declarations it overrides.
///
/// The override edges are the ones this hierarchy proves (see [`overrides_in_family`]); providers
/// still publish only direct declarations. A target that implements a language declaration
/// specially (`kotlin/Any.toString(): String`) asks whether the selected declaration is that one
/// or overrides it, rather than classifying a member by its spelling or shape.
pub(super) fn record(
    source: &dyn SymbolSource,
    functions: &mut FunctionSet,
    edges: &OverrideEdges,
) {
    let recorded = edges
        .overridden_by
        .iter()
        .map(|inherited| {
            let mut overridden = Vec::<crate::types::OverriddenDeclaration>::new();
            for inherited in inherited {
                let identity = function_declaration_identity(&functions.overloads[*inherited]);
                if !overridden.contains(&identity) {
                    overridden.push(identity);
                }
            }
            overridden.into_boxed_slice()
        })
        .collect::<Vec<_>>();
    for (implementation, overridden) in functions.overloads.iter_mut().zip(recorded) {
        // kotlinc calls a declaration that is, or overrides, one of its erased collection
        // signatures through that erased signature, so a call asserts none of its arguments. The
        // source answers it: common code names no platform's collection table.
        let own = function_declaration_identity(implementation);
        if std::iter::once(&own)
            .chain(overridden.iter())
            .any(|declaration| source.erases_collection_argument(declaration))
        {
            implementation.call_sig.erased_params = vec![true; own.params.len()].into();
        }
        implementation.callable.overridden_declarations = overridden;
    }
}
