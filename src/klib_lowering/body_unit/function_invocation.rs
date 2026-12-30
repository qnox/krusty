//! Whether a callee a library body names is the invocation its receiver's function-typed class
//! inherits from the function supertype, which no library serializes as a declaration.

use super::*;

impl Linker<'_, '_> {
    /// A member some library serializes is a declaration, never an inherited invocation.
    pub(super) fn inherits_function_supertype_invocation(
        &self,
        callee: &KlibPublicIdSignature,
        arity: usize,
    ) -> bool {
        let signature = KlibDeclarationSignature::Public(callee.clone());
        matches!(
            self.sources
                .bodies
                .callee_origin(&self.active_module, &signature),
            KlibCalleeOrigin::Missing
        ) && self
            .sources
            .bodies
            .inherited_function_classifier_members(&self.active_module, &signature)
            .iter()
            .any(|member| {
                super::super::klib_types::function_invocation_arity(member) == Some(arity)
            })
    }
}
