//! Runtime entry and export annotations in serialized Kotlin/Native library bodies.

use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction};
use crate::metadata::klib_ir::KlibIrSignature;

use super::super::direct_c_calls::RuntimeEntryShape;
use super::ir_string_annotation;

/// Whether the serialized function `function` is bound to a Kotlin/Native runtime entry by its
/// `@GCUnsafeCall("callee")`. It fills the same [`super::super::direct_c_calls::RuntimeEntryShape`] the
/// metadata view does, so both views share one definition of the binding.
pub(crate) fn is_runtime_entry_ir(arena: &KlibIrArena, function: &KlibIrFunction) -> bool {
    runtime_entry_symbol(arena, function).is_some()
}

/// The runtime symbol a bodyless serialized function is bound to by `@GCUnsafeCall("callee")`:
/// the serialized-IR view of the declaration [`super::super::direct_c_calls::runtime_entry`]
/// authenticates from metadata, through the same [`super::super::direct_c_calls::RuntimeEntryShape`].
pub(crate) fn runtime_entry_symbol<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
) -> Option<&'a str> {
    use crate::metadata::function_flags::{IS_EXPECT, IS_EXTERNAL, IS_INLINE, IS_SUSPEND};
    if function.body.is_some() {
        return None;
    }
    let flags = function.base.flags;
    let parameters = &function.regular_parameters;
    RuntimeEntryShape {
        external: flags & IS_EXTERNAL != 0,
        suspend: flags & IS_SUSPEND != 0,
        inline: flags & IS_INLINE != 0,
        expect: flags & IS_EXPECT != 0,
        vararg: parameters
            .iter()
            .any(|parameter| parameter.vararg_element_type.is_some()),
        context_parameters: !function.context_parameters.is_empty(),
        defaulted_parameters: parameters
            .iter()
            .any(|parameter| parameter.default_value.is_some()),
        callee: ir_string_annotation(
            arena,
            &function.base.annotations,
            &["kotlin", "native", "internal"],
            &["GCUnsafeCall", "<init>"],
        ),
    }
    .callee()
}

/// The symbol the runtime calls back through, named by `@ExportForCppRuntime("name")` on a
/// serialized function that has a body. An application that leaves the name to its default exports
/// the function under its own name, as the Kotlin/Native runtime calls `ThrowCharacterCodingException`.
pub(crate) fn runtime_export_symbol<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
) -> Option<&'a str> {
    function.body.as_ref()?;
    let arguments = super::ir_annotation_arguments::ir_string_annotation_arguments(
        arena,
        &function.base.annotations,
        &["kotlin", "native", "internal"],
        &["ExportForCppRuntime", "<init>"],
    )?;
    match arguments.as_slice() {
        [Some(name)] if !name.is_empty() => Some(name),
        [None] | [Some(_)] => {
            let KlibIrSignature::Public(signature) = &function.base.symbol.signature else {
                return None;
            };
            signature
                .declaration()
                .segments()
                .last()
                .map(String::as_str)
        }
        _ => None,
    }
}
