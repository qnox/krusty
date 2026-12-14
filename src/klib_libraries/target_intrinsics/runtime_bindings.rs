//! Runtime entry and export annotations in serialized Kotlin/Native library bodies.

use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction};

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
/// serialized function that has a body.
pub(crate) fn runtime_export_symbol<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
) -> Option<&'a str> {
    function.body.as_ref()?;
    ir_string_annotation(
        arena,
        &function.base.annotations,
        &["kotlin", "native", "internal"],
        &["ExportForCppRuntime", "<init>"],
    )
}

/// The `@ExportForCppRuntime` symbols the C runtime calls back through while it runs the entry
/// `entry`. The library function exported under each is a root wherever the entry is: nothing in
/// Kotlin calls it, and the entry cannot run without it. Each row is the Kotlin/Native runtime's
/// own contract for that entry (`Kotlin_processUnhandledException` runs the program's unhandled
/// exception hook, which the library keeps in Kotlin).
pub(crate) fn runtime_entry_callbacks(entry: &str) -> &'static [&'static str] {
    match entry {
        "Kotlin_processUnhandledException" => &["Kotlin_runUnhandledExceptionHook"],
        _ => &[],
    }
}
