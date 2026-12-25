//! The callables a body reaches through its library's own producer graph, including the members
//! of a class private to a library file that the graph links as file-local declarations.

use super::{
    ir_signature, KlibCalleeOrigin, KlibDeclarationBodies, KlibDeclarationSignature,
    KlibDependencyCallable, KlibIrFunction,
};

impl KlibDeclarationBodies {
    /// The callable `declaration` reaches in `module`'s producer graph: the declaration it links
    /// to, or, when it links to none, a member of a class private to the library that `module`
    /// itself serializes, which is linked as a file-local declaration of that library (the class
    /// is lowered whole once any member is reached). `admit` is the caller's say over which of
    /// those members it wants; an `external` member and a fake override are never admitted, as
    /// the first is bound by its symbol and the second is no declaration of its own.
    pub(crate) fn reached_callable(
        &self,
        module: &str,
        declaration: &KlibDeclarationSignature,
        admit: impl Fn(&KlibIrFunction) -> bool,
    ) -> Option<KlibDependencyCallable> {
        match self.linked_origin(module, declaration) {
            KlibCalleeOrigin::Exact(callee) => Some(callee),
            KlibCalleeOrigin::Missing
                if self
                    .module_local_function(module, &ir_signature(declaration))
                    .is_some_and(|(_, function)| {
                        function.base.flags & crate::metadata::function_flags::IS_EXTERNAL == 0
                            && function.base.origin != "FAKE_OVERRIDE"
                            && admit(function)
                    }) =>
            {
                Some(KlibDependencyCallable {
                    module: module.to_owned(),
                    declaration: declaration.clone(),
                })
            }
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Ambiguous => None,
        }
    }

    /// A member of a class private to its library, called as a function.
    pub(crate) fn reached_callee(
        &self,
        module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Option<KlibDependencyCallable> {
        self.reached_callable(module, declaration, |function| !function.constructor)
    }

    /// The function its own library serializes under the file-local `identity`: a member of a
    /// class private to the library, a local function, or a local class's constructor.
    pub(crate) fn file_local_function(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&KlibIrFunction> {
        matches!(
            identity.declaration,
            KlibDeclarationSignature::FileLocal { .. }
        )
        .then(|| self.module_local_function(&identity.module, &ir_signature(&identity.declaration)))
        .flatten()
        .map(|(_, function)| function)
    }

    /// The function `identity` names when it is a member a class private to its library file
    /// declares directly, linked as a file-local declaration of that library. A constructor is
    /// not one.
    pub(crate) fn private_class_member(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&KlibIrFunction> {
        let function = self.file_local_function(identity)?;
        (!function.constructor
            && self
                .module_class_declaring(&identity.module, &ir_signature(&identity.declaration))
                .is_some())
        .then_some(function)
    }

    /// Whether `identity` is an abstract member of a class private to its library file. Such a
    /// class is lowered whole by the unit, so the member is a slot of its own dispatch table, which
    /// every call of it dispatches through; no provider declares it.
    pub(crate) fn is_abstract_member_of_local_class(
        &self,
        identity: &KlibDependencyCallable,
    ) -> bool {
        self.private_class_member(identity).is_some_and(|function| {
            function.body.is_none()
                && crate::metadata::semantic::declaration_modality(function.base.flags)
                    == crate::metadata::semantic::KotlinModality::Abstract
        })
    }
}
