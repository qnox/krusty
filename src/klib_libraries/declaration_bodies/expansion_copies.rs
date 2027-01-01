//! The callables a prepared copy of a suspend inline function expands.

use super::*;

impl KlibDeclarationBodies {
    /// The callables the prepared copy of the suspend inline function `identity` names, resolved
    /// as the library's own bodies are: a call of it expands that copy, not the ordinary body. No
    /// copy, or a function that is not a suspend inline one, names none.
    pub(crate) fn expansion_copy_callables(
        &self,
        copies: &KlibDeclarationBodies,
        identity: &KlibDependencyCallable,
        forms: crate::metadata::klib_ir::tree::EmittedCallForms,
    ) -> Vec<KlibDependencyCallable> {
        use crate::metadata::function_flags::{IS_INLINE, IS_SUSPEND};
        let Some((_, arena, function)) = copies.function_with_trees(identity) else {
            return Vec::new();
        };
        let flags = function.base.flags;
        if flags & IS_INLINE == 0 || flags & IS_SUSPEND == 0 {
            return Vec::new();
        }
        arena
            .emitted_callable_symbols(function, forms)
            .into_iter()
            .filter_map(|symbol| declaration_signature(&symbol.signature))
            .filter_map(|declaration| self.host_or_linked_callee(&identity.module, &declaration))
            .collect()
    }
}
