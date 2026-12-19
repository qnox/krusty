//! The Wasm carrier of an external JavaScript reference.
//!
//! An externref isn't an eqref. Kotlin can hold the wrapper in ordinary reference slots and
//! the JavaScript adapter receives the original externref. The loader keeps wrappers for JavaScript
//! objects weakly keyed by identity, so repeated crossings preserve Kotlin reference equality.

use super::encode::{
    BlockType, Code, CompositeType, FieldType, Function, HeapType, Module, StorageType, ValType,
};

pub(super) const EXTERN_REF: ValType = ValType::Ref {
    nullable: true,
    heap: HeapType::Extern,
};
pub(super) const BOX_REFERENCE: &str = "krusty_box_js_reference";

#[derive(Default)]
pub(super) struct ExternalReference {
    wrapper: Option<u32>,
    exports_box_reference: bool,
}

impl ExternalReference {
    fn wrapper(&mut self, module: &mut Module) -> u32 {
        *self.wrapper.get_or_insert_with(|| {
            module.ty(CompositeType::Struct(vec![FieldType {
                storage: StorageType::Val(EXTERN_REF),
                mutable: false,
            }]))
        })
    }

    pub(super) fn define_export(&mut self, module: &mut Module) {
        if self.exports_box_reference {
            return;
        }
        let wrapper = self.wrapper(module);
        let ty = module.func_type(vec![EXTERN_REF], vec![ValType::reference(wrapper)]);
        let index = module.declare();
        let mut code = Code::default();
        code.local_get(0).ref_as_non_null().struct_new(wrapper);
        module.define(
            index,
            Function {
                ty,
                locals: Vec::new(),
                code,
            },
        );
        module.export_function(BOX_REFERENCE, index);
        self.exports_box_reference = true;
    }

    pub(super) fn unwrap(
        &mut self,
        module: &mut Module,
        code: &mut Code,
        parameter: u32,
        nullable: bool,
    ) {
        let wrapper = self.wrapper(module);
        if nullable {
            code.local_get(parameter)
                .ref_is_null()
                .if_(BlockType::Value(EXTERN_REF))
                .ref_null(HeapType::Extern)
                .else_();
        }
        code.local_get(parameter)
            .ref_cast(false, HeapType::Concrete(wrapper))
            .struct_get(wrapper, 0);
        if nullable {
            code.end();
        }
    }
}
