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

/// One edge of the Kotlin/Native C runtime's contract with the standard library: while the runtime
/// runs `entry`, a `@GCUnsafeCall` symbol, it calls back into the library function exported to it
/// as `export`, a `@ExportForCppRuntime` symbol. Nothing in Kotlin calls that function, and the
/// entry cannot run without it, so it is a root wherever the entry is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeCallback {
    pub entry: &'static str,
    pub export: &'static str,
}

/// Every such edge of krusty's Native C runtime. The runtime owns this list: the Native backend's
/// tests read the runtime's sources and require exactly these entries to call exactly these
/// exports, each of which the runtime defines weakly so that a program that never reaches the
/// library's export links the default. Kotlin/Native keeps every `@ExportForCppRuntime` function
/// for the same reason; a program here keeps only those its entries reach.
pub const RUNTIME_CALLBACKS: &[RuntimeCallback] = &[RuntimeCallback {
    entry: "Kotlin_processUnhandledException",
    export: "Kotlin_runUnhandledExceptionHook",
}];

/// The `@ExportForCppRuntime` symbols the C runtime calls back through while it runs the entry
/// `entry`, from [`RUNTIME_CALLBACKS`].
pub(crate) fn runtime_entry_callbacks(entry: &str) -> impl Iterator<Item = &'static str> + '_ {
    RUNTIME_CALLBACKS
        .iter()
        .filter(move |callback| callback.entry == entry)
        .map(|callback| callback.export)
}
