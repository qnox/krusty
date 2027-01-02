//! Declaring and filling a class's `$$delegatedProperties`, the array
//! [`crate::property_references::DelegatedPropertyArrays`] chose for its delegated-property
//! operands.

use super::*;
use crate::property_references::delegated_arrays as array;

/// `static final synthetic`, package-private: kotlinc's access for the array.
const ACCESS: u16 = 0x1018;

fn elements<'a>(env: &EmitEnv<'a>, owner: TypeName) -> Option<&'a [krusty::ir::ExprId]> {
    env.property_reference_realizations
        .delegated_arrays
        .elements(owner)
}

/// Whether `owner` has an array, so its `<clinit>` must exist to fill it.
pub(super) fn exists(env: &EmitEnv<'_>, owner: TypeName) -> bool {
    elements(env, owner).is_some()
}

/// Declare `owner`'s array at the head of its field table, interned with the field visit.
pub(super) fn declare(env: &EmitEnv<'_>, owner: TypeName, cw: &mut ClassWriter) {
    declare_with(env, owner, cw, ACCESS);
}

/// Declare an interface's array: every interface field is `public`, so kotlinc's is too.
pub(super) fn declare_in_interface(env: &EmitEnv<'_>, owner: TypeName, cw: &mut ClassWriter) {
    declare_with(env, owner, cw, ACCESS | 0x0001);
}

fn declare_with(env: &EmitEnv<'_>, owner: TypeName, cw: &mut ClassWriter, access: u16) {
    if exists(env, owner) {
        let field = (
            access,
            env.property_reference_realizations
                .delegated_arrays
                .field_name(owner),
            array::DESCRIPTOR,
        );
        cw.add_field_late_leading(field, Some(array::SIGNATURE), None);
    }
}

impl Emitter<'_> {
    /// Fill `owner`'s array, as kotlinc's `<clinit>` does before anything else: build it through a
    /// local, one element per slot, then store it. The owning initializer decides whether kotlinc
    /// retains those instruction line marks; `internal_name` is `owner`'s class-file spelling,
    /// which the field reference names.
    pub(super) fn emit_delegated_property_array(
        &mut self,
        env: &EmitEnv<'_>,
        owner: TypeName,
        internal_name: &str,
        code: &mut CodeBuilder,
    ) {
        let Some(elements) = elements(env, owner) else {
            return;
        };
        super::vararg::emit_packed_array(
            self,
            super::vararg::NewArray {
                ty: &array::array_type(),
                reified_marker: None,
                source: None,
            },
            elements,
            &[],
            code,
        );
        let reference = self.cw.fieldref(
            internal_name,
            env.property_reference_realizations
                .delegated_arrays
                .field_name(owner),
            array::DESCRIPTOR,
        );
        code.putstatic(reference, 1);
    }
}

/// Give `class` a `<clinit>` that only fills its array, when it has one. A class with other static
/// initialization fills the array from its own `<clinit>` instead.
pub(super) fn add_initializer(
    ir: &IrFile,
    env: &EmitEnv<'_>,
    class: &krusty::ir::IrClass,
    internal: &str,
    facade: &str,
    cw: &mut ClassWriter,
) {
    if !exists(env, class.fq_name) {
        return;
    }
    cw.seed_utf8("<clinit>");
    cw.seed_utf8("()V");
    let mut emitter = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner: Some(StaticOwner::Class(class.fq_name)),
            owner: internal,
            facade,
        },
        Ty::Unit,
        std::iter::empty(),
    );
    emitter.enter_class_initializer(env.signature_symbols);
    let mut code = CodeBuilder::new(0);
    emitter.emit_delegated_property_array(env, class.fq_name, internal, &mut code);
    emitter.cw.omit_method_lines("<clinit>", "()V");
    code.ret_void();
    let locals = emitter.frame.max();
    env.run
        .finish_code::<0x0008>(emitter.cw, "<clinit>", "()V", &mut code, locals);
}

impl<'a> EmitEnv<'a> {
    /// The local delegated properties each class's Kotlin metadata lists.
    pub(super) fn local_delegated(&self) -> &'a LocalDelegatedProperties {
        &self.property_reference_realizations.local_delegated
    }
}
