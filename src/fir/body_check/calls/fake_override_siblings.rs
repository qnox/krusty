//! The call targets a fake-override call keeps for the sibling declarations it merges.

use crate::fir::{ResolvedFunctionOverrideTarget, ResolvedModuleIndex};
use crate::libraries::FakeOverrideSibling;

/// `siblings` as the checked targets of `index`; a module declaration the index does not carry
/// has no callable and is dropped.
pub(super) fn resolve(
    index: &ResolvedModuleIndex,
    siblings: &[FakeOverrideSibling],
) -> Box<[ResolvedFunctionOverrideTarget]> {
    siblings
        .iter()
        .filter_map(|sibling| match *sibling {
            FakeOverrideSibling::Module(declaration) => index
                .callable_for_declaration(declaration)
                .map(|callable| ResolvedFunctionOverrideTarget::Module(callable.id)),
            FakeOverrideSibling::External(external) => {
                Some(ResolvedFunctionOverrideTarget::External(external))
            }
        })
        .collect()
}
