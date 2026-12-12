//! Convert Kotlin reference carriers at calls of the authenticated Wasm JS stdlib declarations.

use super::*;
use krusty::libraries::{CompilerIntrinsic, RuntimeExceptionKind};

pub(super) fn is_conversion(operation: CompilerIntrinsic) -> bool {
    matches!(
        operation,
        CompilerIntrinsic::JsReferenceCreate
            | CompilerIntrinsic::JsReferenceGet
            | CompilerIntrinsic::JsUncheckedCast
    )
}

impl Body<'_> {
    pub(super) fn js_reference_conversion(
        &mut self,
        operation: CompilerIntrinsic,
        receiver: u32,
        result: Ty,
    ) -> Result<(), Unsupported> {
        let any = Ty::obj_name(krusty::types::wk::any());
        self.value(receiver, any)?;
        match operation {
            CompilerIntrinsic::JsReferenceCreate => {
                self.code.ref_as_non_null().extern_convert_any();
                let wrap = self.runtime.js_external_reference.canonical_box(
                    self.module,
                    &mut self.runtime.js_functions,
                    (self.runtime.chars, self.runtime.string),
                );
                self.code.call(wrap);
                Ok(())
            }
            CompilerIntrinsic::JsReferenceGet => self.recover_js_reference(any, result),
            CompilerIntrinsic::JsUncheckedCast => Ok(()),
            _ => Err("an unauthenticated JavaScript reference conversion".into()),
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
