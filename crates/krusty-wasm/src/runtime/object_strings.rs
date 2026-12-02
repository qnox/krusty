//! `toString()` of a runtime reference, and the default bodies of `kotlin.Any.toString` and
//! `kotlin.Throwable.toString` that tables hold.
//!
//! A value read as `Any?` is `null`, a `String` (which is not an object of the class model, see
//! `super::super::objects`), or an object, which answers through the `toString` slot of its table.
//! The defaults are kotlinc-wasm's library bodies:
//!
//! - `Any.toString` is the class's qualified name, `@`, and the object's identity hash in decimal
//!   (`super::super::identity`).
//! - `Throwable.toString` is the class's name, then `: ` and the message when there is one. The
//!   name is the qualified one under `wasm-js` and the simple one under `wasm-wasi`, whose library
//!   body names the class by its `simpleName`.
//! - `Enum.toString` is the constant's `name`.
//!
//! Each body takes its class's name as data. One function per class name stands in the table, and
//! it hands that name to the shared rendering.

use super::*;
use crate::identity::HASH_FIELD;
use crate::objects::ENUM_NAME_FIELD;
use crate::objects::REFERENCE;
use crate::target::WasmTarget;
use krusty::backend::class_names::{member_class_names, ClassNames};
use krusty::fx_hash::HashMap;
use krusty::types::{Ty, TypeName};

/// Function indices of the string rendering of objects.
pub(crate) struct ObjectStrings {
    /// `(Any?) -> String`: `value.toString()`, or `"null"`.
    pub(crate) any_to_string: u32,
    /// The `toString` slot body of every enum class: `kotlin.Enum`'s, the constant's `name`.
    pub(crate) enum_name: u32,
    /// `(name: String, this: $Identified) -> String`: `Any.toString`'s default.
    identity_string: u32,
    /// `(name: String, this: Throwable) -> String`: `Throwable.toString`'s default.
    throwable_string: u32,
    /// The `toString` slot body of each printed class name, by the default it renders. A body
    /// depends on nothing else, so classes printed alike share one.
    slots: HashMap<(String, Rendering), u32>,
    /// `(this) -> String`: a default rendering of `this` by its own class's name, read from its
    /// table's type information, for a `super` call that reaches the default from an override.
    base_slots: HashMap<Rendering, u32>,
    /// The target, whose library chooses the name `Throwable.toString` prints.
    target: WasmTarget,
}

/// Which library default a `toString` slot body renders.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Rendering {
    Identity,
    Throwable,
}

impl ObjectStrings {
    pub(super) fn declare(module: &mut Module, target: WasmTarget) -> Self {
        Self {
            any_to_string: module.declare(),
            enum_name: module.declare(),
            identity_string: module.declare(),
            throwable_string: module.declare(),
            slots: HashMap::default(),
            base_slots: HashMap::default(),
            target,
        }
    }
}

impl Runtime {
    pub(super) fn define_object_strings(&mut self, module: &mut Module) {
        self.define_any_to_string(module);
        self.define_enum_name(module);
        self.define_identity_string(module);
        self.define_throwable_string(module);
    }

    /// The `toString` slot body of `kotlin.Any`'s default for instances of a class which extends
    /// `$Identified` and which Kotlin names `names`.
    pub(crate) fn identity_to_string(&mut self, module: &mut Module, names: &ClassNames) -> u32 {
        self.named_slot(module, &names.qualified, Rendering::Identity)
    }

    /// The `toString` slot body of `kotlin.Any`'s default for a function value, an instance of a
    /// class kotlinc-wasm names for its shape or its `fun interface` (`crate::function_value_names`),
    /// printed by that name.
    pub(crate) fn function_value_to_string(&mut self, module: &mut Module, name: &str) -> u32 {
        self.named_slot(module, name, Rendering::Identity)
    }

    /// The `toString` slot body of `kotlin.Throwable`'s default for instances of an exception
    /// class which Kotlin names `names`.
    pub(crate) fn throwable_to_string(&mut self, module: &mut Module, names: &ClassNames) -> u32 {
        let name = match self.object_strings.target {
            WasmTarget::Js => &names.qualified,
            WasmTarget::Wasi => &names.simple,
        };
        let name = name.clone();
        self.named_slot(module, &name, Rendering::Throwable)
    }

    /// `kotlin.Any.toString`'s default, or `kotlin.Throwable.toString`'s when `throwable`, for a
    /// `super` call reaching it from an override: the name is the one the receiver's own class
    /// publishes, which is what the library body reads through `this::class`, since the caller
    /// may be the override of a class the receiver's class extends.
    pub(crate) fn base_to_string(&mut self, module: &mut Module, throwable: bool) -> u32 {
        let kind = if throwable {
            Rendering::Throwable
        } else {
            Rendering::Identity
        };
        if let Some(function) = self.object_strings.base_slots.get(&kind) {
            return *function;
        }
        let info = self.objects.type_infos.ty;
        let string = self.nullable_string_type();
        let mut code = Code::default();
        code.local_get(0)
            .ref_cast(false, HeapType::Concrete(self.objects.object))
            .struct_get(self.objects.object, 0)
            .struct_get(self.objects.any_table, crate::objects::TYPE_INFO_FIELD)
            .ref_as_non_null()
            .local_tee(1);
        let rendering = match (kind, self.object_strings.target) {
            // The `wasm-wasi` library names a throwable's class by its `simpleName`, which an
            // anonymous class has none of; the rendered name stands in for it there.
            (Rendering::Throwable, WasmTarget::Wasi) => {
                code.struct_get(info, crate::class_tokens::SIMPLE_NAME_FIELD)
                    .local_tee(2)
                    .ref_is_null()
                    .if_(BlockType::Value(string))
                    .local_get(1)
                    .struct_get(info, crate::class_tokens::RENDERED_NAME_FIELD)
                    .else_()
                    .local_get(2)
                    .end();
                self.object_strings.throwable_string
            }
            (Rendering::Throwable, WasmTarget::Js) => {
                code.struct_get(info, crate::class_tokens::RENDERED_NAME_FIELD);
                self.object_strings.throwable_string
            }
            (Rendering::Identity, _) => {
                code.struct_get(info, crate::class_tokens::RENDERED_NAME_FIELD);
                self.object_strings.identity_string
            }
        };
        code.ref_as_non_null().local_get(0).call(rendering);
        let function = module.declare();
        let ty = self.objects.any_slot_types[2];
        let locals = vec![ValType::reference(info), string];
        module.define(function, Function { ty, locals, code });
        self.object_strings.base_slots.insert(kind, function);
        function
    }

    /// A `toString` slot body answering the constant `text`: the rendering of a class whose every
    /// instance prints alike (`kotlin.Unit`).
    pub(crate) fn constant_to_string(&mut self, module: &mut Module, text: &str) -> u32 {
        let mut code = Code::default();
        self.ascii_constant(module, &mut code, text);
        let function = module.declare();
        let ty = self.objects.any_slot_types[2];
        let locals = Vec::new();
        module.define(function, Function { ty, locals, code });
        function
    }

    /// Define the reference-array `toString` slot as `kotlin.Any`'s default for `kotlin.Array`.
    /// A primitive array's slot is defined when that classifier's object type is declared.
    pub(super) fn define_reference_array_to_string(&mut self, module: &mut Module, function: u32) {
        self.define_array_to_string(module, function, krusty::types::wk::array());
    }

    fn define_array_to_string(&mut self, module: &mut Module, function: u32, class: TypeName) {
        let name = member_class_names(class).qualified;
        self.define_named_slot(module, function, &name, Rendering::Identity);
    }

    /// The slot body rendering `kind` for a class printed as `name`: one per printed name.
    fn named_slot(&mut self, module: &mut Module, name: &str, kind: Rendering) -> u32 {
        if let Some(function) = self.object_strings.slots.get(&(name.to_owned(), kind)) {
            return *function;
        }
        let function = module.declare();
        self.define_named_slot(module, function, name, kind);
        function
    }

    fn define_named_slot(
        &mut self,
        module: &mut Module,
        function: u32,
        name: &str,
        kind: Rendering,
    ) {
        let rendering = match kind {
            Rendering::Identity => self.object_strings.identity_string,
            Rendering::Throwable => self.object_strings.throwable_string,
        };
        let mut code = Code::default();
        self.ascii_constant(module, &mut code, name);
        code.local_get(0).call(rendering);
        let ty = self.objects.any_slot_types[2];
        let locals = Vec::new();
        module.define(function, Function { ty, locals, code });
        self.object_strings
            .slots
            .insert((name.to_owned(), kind), function);
    }

    /// Define `function`, the `toString` slot of an unsigned array class: its simple name and its
    /// storage array's contents as the value class renders them, `UIntArray(storage=[1, 2])`,
    /// each element read as the signed number the storage array holds. `object` is the class's array object type and
    /// `storage` the signed array its elements live in.
    pub(crate) fn define_unsigned_array_to_string(
        &mut self,
        module: &mut Module,
        function: u32,
        (object, storage): (u32, u32),
        (name, element): (&str, Ty),
    ) {
        let ty = self.objects.any_slot_types[2];
        let concat = self.string_concat;
        let (elements, index, text) = (1, 2, 3);
        let mut code = Code::default();
        self.ascii_constant(module, &mut code, &format!("{name}(storage=["));
        code.local_set(text)
            .local_get(0)
            .ref_cast(false, HeapType::Concrete(object))
            .struct_get(object, crate::array_objects::STORAGE_FIELD)
            .local_set(elements)
            .i32_const(0)
            .local_set(index)
            .block(BlockType::Empty)
            .loop_(BlockType::Empty)
            .local_get(index)
            .local_get(elements)
            .ref_as_non_null()
            .array_len()
            .op(GE_S32)
            .br_if(1)
            .local_get(index)
            .if_(BlockType::Empty)
            .local_get(text)
            .ref_as_non_null();
        self.ascii_constant(module, &mut code, ", ");
        code.call(concat)
            .local_set(text)
            .end()
            .local_get(text)
            .ref_as_non_null()
            .local_get(elements)
            .ref_as_non_null()
            .local_get(index);
        // The storage is the signed array of the same width, so each element prints as the
        // signed number: `UIntArray(storage=[-1])` holds the maximum.
        match element {
            Ty::UByte | Ty::UShort => {
                code.array_get_s(storage).call(self.string_of_i32);
            }
            Ty::ULong => {
                code.array_get(storage).call(self.string_of_i64);
            }
            _ => {
                code.array_get(storage).call(self.string_of_i32);
            }
        }
        code.call(concat)
            .local_set(text)
            .local_get(index)
            .i32_const(1)
            .op(ADD32)
            .local_set(index)
            .br(0)
            .end()
            .end()
            .local_get(text)
            .ref_as_non_null();
        self.ascii_constant(module, &mut code, "])");
        code.call(concat);
        let locals = vec![
            ValType::nullable(storage),
            ValType::I32,
            self.nullable_string_type(),
        ];
        module.define(function, Function { ty, locals, code });
    }

    fn define_any_to_string(&mut self, module: &mut Module) {
        let string = self.string_type();
        let ty = module.func_type(vec![REFERENCE], vec![string]);
        let string_heap = HeapType::Concrete(self.string);
        let object = self.objects.object;
        let slot = krusty::backend::class_tables::AnyMember::ToString.slot();
        let mut code = Code::default();
        code.local_get(0)
            .ref_is_null()
            .if_(BlockType::Value(string));
        self.ascii_constant(module, &mut code, "null");
        code.else_()
            .local_get(0)
            .ref_test(false, string_heap)
            .if_(BlockType::Value(string))
            .local_get(0)
            .ref_cast(false, string_heap)
            .else_()
            .local_get(0)
            .local_get(0)
            .ref_cast(false, HeapType::Concrete(object))
            .struct_get(object, 0)
            .struct_get(self.objects.any_table, slot)
            .call_ref(self.objects.any_slot_types[slot as usize])
            .ref_as_non_null()
            .end()
            .end();
        let locals = Vec::new();
        module.define(
            self.object_strings.any_to_string,
            Function { ty, locals, code },
        );
    }

    fn define_enum_name(&mut self, module: &mut Module) {
        let base = self.objects.enum_base;
        let mut code = Code::default();
        code.local_get(0)
            .ref_cast(false, HeapType::Concrete(base))
            .struct_get(base, ENUM_NAME_FIELD);
        let ty = self.objects.any_slot_types[2];
        let locals = Vec::new();
        module.define(self.object_strings.enum_name, Function { ty, locals, code });
    }

    /// `name + "@" + identityHashCode().toString()`.
    fn define_identity_string(&mut self, module: &mut Module) {
        let string = self.string_type();
        let ty = module.func_type(vec![string, REFERENCE], vec![string]);
        let identified = self.objects.identified;
        let mut code = Code::default();
        code.local_get(0);
        self.ascii_constant(module, &mut code, "@");
        code.call(self.string_concat)
            .local_get(1)
            .ref_cast(false, HeapType::Concrete(identified))
            .struct_get(identified, HASH_FIELD)
            .call(self.string_of_i32)
            .call(self.string_concat);
        let locals = Vec::new();
        module.define(
            self.object_strings.identity_string,
            Function { ty, locals, code },
        );
    }

    /// `name`, then `": " + message` when the message is not `null`.
    fn define_throwable_string(&mut self, module: &mut Module) {
        let string = self.string_type();
        let ty = module.func_type(vec![string, REFERENCE], vec![string]);
        let message = 2;
        let mut code = Code::default();
        code.local_get(1);
        self.exceptions.call_member(
            &mut code,
            &self.objects,
            1,
            krusty::backend::class_tables::ThrowableMember::Message,
        );
        code.local_tee(message)
            .ref_is_null()
            .if_(BlockType::Value(string))
            .local_get(0)
            .else_()
            .local_get(0);
        self.ascii_constant(module, &mut code, ": ");
        code.call(self.string_concat)
            .local_get(message)
            .ref_as_non_null()
            .call(self.string_concat)
            .end();
        let locals = vec![self.nullable_string_type()];
        module.define(
            self.object_strings.throwable_string,
            Function { ty, locals, code },
        );
    }
}
