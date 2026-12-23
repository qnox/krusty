//! Convert Kotlin reference carriers at calls of the authenticated Wasm JS stdlib declarations.

use super::*;
use krusty::libraries::RuntimeExceptionKind;

use krusty::backend::{BackendCallableFact, DependencyCallableSignature};
use krusty::libraries::{ExternalCallableKind, KlibDeclarationSignature};
use krusty::types::{type_name, SemanticCallableOwner};

/// Which declaration of the Wasm JS stdlib's reference conversions a call selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::codegen) enum JsReferenceCall {
    /// `T.toJsReference()`: the Kotlin value as a JavaScript reference.
    Create,
    /// `JsReference<T>.get()`: the Kotlin value a JavaScript reference carries.
    Get,
    /// `JsAny.unsafeCast()`: the same reference at another JavaScript reference type.
    UncheckedCast,
}

/// The call `signature` declares, when it is exactly one of the three extensions of package
/// `kotlin.js` whose serialized identity names a reference conversion. The target realizes the
/// call itself: the stdlib bodies are codegen markers over its own reference layout.
pub(in crate::codegen) fn recognize(
    signature: DependencyCallableSignature<'_>,
) -> Option<JsReferenceCall> {
    let Some(KlibDeclarationSignature::Public(declaration)) = signature.declaration else {
        return None;
    };
    if signature.owner != SemanticCallableOwner::Package(type_name("kotlin/js"))
        || signature.kind != ExternalCallableKind::Extension
        || signature.parameters.len() != 1
        || declaration.package().segments() != ["kotlin", "js"]
        || declaration.mask() != 0
    {
        return None;
    }
    let [name] = declaration.declaration().segments() else {
        return None;
    };
    match (name.as_str(), declaration.member_id()?) {
        ("toJsReference", 0xf94e622f3e8c69c7) if signature.name == "toJsReference" => {
            Some(JsReferenceCall::Create)
        }
        ("get", 0xdb4d846754c95140) if signature.name == "get" => Some(JsReferenceCall::Get),
        ("unsafeCast", 0xbd723e6e8236a5a7) if signature.name == "unsafeCast" => {
            Some(JsReferenceCall::UncheckedCast)
        }
        _ => None,
    }
}

/// The reference conversion `fact` declares, if any.
pub(in crate::codegen) fn call_of(fact: &BackendCallableFact) -> Option<JsReferenceCall> {
    recognize(fact.declared_signature()?)
}

impl Body<'_> {
    pub(super) fn js_reference_conversion(
        &mut self,
        call: JsReferenceCall,
        receiver: u32,
        result: Ty,
    ) -> Result<(), Unsupported> {
        let any = Ty::obj_name(krusty::types::wk::any());
        self.value(receiver, any)?;
        match call {
            JsReferenceCall::Create => {
                self.code.ref_as_non_null().extern_convert_any();
                let wrap = self.runtime.js_external_reference.canonical_box(
                    self.module,
                    &mut self.runtime.js_functions,
                    (self.runtime.chars, self.runtime.string),
                );
                self.code.call(wrap);
                Ok(())
            }
            JsReferenceCall::Get => self.recover_js_reference(any, result),
            JsReferenceCall::UncheckedCast => Ok(()),
        }
    }

    fn recover_js_reference(&mut self, any: Ty, result: Ty) -> Result<(), Unsupported> {
        self.runtime
            .js_external_reference
            .unwrap_non_null(self.module, &mut self.code);
        let value = self.local(ValType::Ref {
            nullable: true,
            heap: HeapType::Any,
        });
        // An internalized JS primitive can be an i31. Kotlin's values here are GC objects,
        // including the existing primitive boxes and strings.
        self.code
            .any_convert_extern()
            .local_tee(value)
            .ref_test(false, HeapType::Struct)
            .local_get(value)
            .ref_test(false, HeapType::Array)
            .op(OR32)
            .op(EQZ32)
            .if_(BlockType::Empty);
        let failure = self.runtime.exception_class(
            self.module,
            self.classifiers,
            RuntimeExceptionKind::ClassCast.classifier(),
        )?;
        let message = self.local(ValType::nullable(self.runtime.string));
        self.string_constant("JsReference doesn't contain a Kotlin type");
        self.code.local_set(message);
        self.runtime.exceptions.construct_class(
            &mut self.code,
            failure,
            Some(message),
            self.runtime.string,
        )?;
        self.code
            .throw(self.runtime.exceptions.tag)
            .end()
            .local_get(value)
            .ref_cast(false, HeapType::Eq);
        self.coerce_emitted_value(any, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::Ty;

    #[test]
    fn a_call_without_its_serialized_declaration_is_no_reference_conversion() {
        let js_any = [Ty::obj("kotlin/js/JsAny")];
        for name in ["toJsReference", "get", "unsafeCast"] {
            assert_eq!(
                recognize(DependencyCallableSignature {
                    owner: SemanticCallableOwner::Package(type_name("kotlin/js")),
                    name,
                    kind: ExternalCallableKind::Extension,
                    parameters: &js_any,
                    result: Ty::obj("kotlin/js/JsAny"),
                    declaration: None,
                }),
                None
            );
        }
    }
}
