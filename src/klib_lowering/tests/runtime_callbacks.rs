//! The library functions the target runtime calls back into while it runs a runtime entry.

use crate::symbol_source::{SymbolNamespace, SymbolSource};

fn function_identity(
    libraries: &crate::klib_libraries::KlibLibraries,
    package: &str,
    name: &str,
) -> crate::libraries::KlibDependencyCallable {
    let symbols = libraries.symbols(
        SymbolNamespace::Package(crate::types::type_name(package)),
        name,
    );
    let [function] = symbols.callables.functions() else {
        panic!("one {package}.{name}");
    };
    let identity = function
        .callable
        .external_identity
        .unwrap_or_else(|| panic!("{package}.{name} identity"));
    libraries
        .external_callable(identity)
        .and_then(|realization| realization.dependency_callable)
        .unwrap_or_else(|| panic!("{package}.{name} dependency identity"))
}

#[test]
fn the_unhandled_exception_entry_reaches_the_hook_the_library_exports_to_the_runtime() {
    let Some(root) = super::distribution_root() else {
        return;
    };
    let libraries = super::stdlib(&root);
    let entry = function_identity(&libraries, "kotlin/native", "processUnhandledException");
    let callbacks = libraries.runtime_callbacks(&entry);
    let [callback] = callbacks.as_slice() else {
        panic!("one callback of the entry, found {callbacks:?}");
    };
    let (arena, function) = libraries
        .declaration_bodies()
        .function(callback)
        .expect("the exported hook runner is serialized");
    assert_eq!(
        crate::klib_libraries::runtime_export_symbol(arena, function),
        Some("Kotlin_runUnhandledExceptionHook")
    );
    assert!(function.body.is_some());

    // A function that is not a runtime entry reaches no export.
    let unrelated = function_identity(&libraries, "kotlin/native", "setUnhandledExceptionHook");
    assert_eq!(libraries.runtime_callbacks(&unrelated), Vec::new());
}
