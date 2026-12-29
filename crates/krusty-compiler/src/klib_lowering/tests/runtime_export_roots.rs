//! The library functions the target runtime calls, which are roots of the program.

use crate::symbol_source::SymbolSource;

fn symbols(names: &[&str]) -> crate::fx_hash::HashSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn exported_symbols(
    libraries: &crate::klib_libraries::KlibLibraries,
    roots: &[crate::libraries::KlibDependencyCallable],
) -> Vec<String> {
    roots
        .iter()
        .map(|root| {
            let (arena, function) = libraries
                .declaration_bodies()
                .function(root)
                .expect("a root is a serialized function");
            assert!(function.body.is_some(), "{root:?} has a body to emit");
            crate::klib_libraries::runtime_export_symbol(arena, function)
                .expect("a root is exported to the runtime")
                .to_owned()
        })
        .collect()
}

#[test]
fn a_library_function_exported_under_a_symbol_the_runtime_references_is_a_root() {
    let Some(root) = super::distribution_root() else {
        return;
    };
    let libraries = super::stdlib(&root).with_runtime_exports(symbols(&[
        "Kotlin_runUnhandledExceptionHook",
        "kt_os_thread_begin",
    ]));
    let roots = libraries.runtime_export_roots();
    assert_eq!(
        exported_symbols(&libraries, &roots),
        ["Kotlin_runUnhandledExceptionHook"],
        "the hook runner is the one function the library exports under a referenced symbol"
    );
}

#[test]
fn a_library_export_the_runtime_does_not_reference_is_no_root() {
    let Some(root) = super::distribution_root() else {
        return;
    };
    let libraries = super::stdlib(&root);
    assert_eq!(libraries.runtime_export_roots(), Vec::new());
    let unrelated = libraries.with_runtime_exports(symbols(&["kt_os_thread_begin"]));
    assert_eq!(
        unrelated.runtime_export_roots(),
        Vec::new(),
        "a symbol no library exports to the runtime roots nothing"
    );
}

#[test]
fn a_library_function_exported_without_a_symbol_roots_under_its_own_name() {
    let Some(root) = super::distribution_root() else {
        return;
    };
    let libraries =
        super::stdlib(&root).with_runtime_exports(symbols(&["makePermanentWeakReferenceImpl"]));
    let roots = libraries.runtime_export_roots();
    assert_eq!(
        exported_symbols(&libraries, &roots),
        ["makePermanentWeakReferenceImpl"],
        "the weak-reference factory names no symbol, so the function's own name is it"
    );
}
