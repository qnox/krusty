//! Members of an external class private to its file, which the JavaScript host implements.

use super::*;

impl KlibDeclarationBodies {
    /// The callee a serialized declaration names in `module`: a member of an external class
    /// private to its file is the host's operation, which its declaring class classifies before
    /// any lookup; every other declaration is the one library declaration it links to exactly.
    pub(super) fn host_or_linked_callee(
        &self,
        module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Option<KlibDependencyCallable> {
        if let Some(member) = self.external_class_member(module, declaration) {
            return Some(member);
        }
        match self.linked_origin(module, declaration) {
            KlibCalleeOrigin::Exact(callee) => Some(callee),
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Ambiguous => None,
        }
    }

    /// The constructor or method of a class private to its file that the host implements, as the
    /// member `declaration` names in `module`'s own serialization. Such a class is never
    /// materialized: its members are the operations a body calls.
    fn external_class_member(
        &self,
        module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Option<KlibDependencyCallable> {
        let KlibDeclarationSignature::FileLocal { .. } = declaration else {
            return None;
        };
        if !self.is_wasm_js_module(module) {
            return None;
        }
        let signature = ir_signature(declaration);
        let (arena, class) = self.module_class_declaring(module, &signature)?;
        (crate::metadata::semantic::class_is_external(class.base.flags)
            && class.members.iter().any(|member| {
                matches!(member, KlibIrMember::Function(id)
                    if arena.function(*id).base.symbol.signature == signature)
            }))
        .then(|| KlibDependencyCallable {
            module: module.to_owned(),
            declaration: declaration.clone(),
        })
    }
}
