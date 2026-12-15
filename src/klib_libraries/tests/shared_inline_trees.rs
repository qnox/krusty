//! Prepared-inline trees of the Native stdlib are shared per archive generation, whatever the input
//! set selects.

use std::sync::Arc;

use super::super::shared_trees::SharedTrees;
use super::analysis::native_stdlib;
use crate::klib::KlibArchive;
use crate::metadata::klib_ir::KlibIrSignature;

#[test]
fn prepared_inline_trees_are_shared_per_generation_and_stay_within_the_selection() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
            .unwrap();
    let archive = KlibArchive::open(&path).expect("the Native stdlib opens");
    assert!(archive.has_inlinable_ir());
    let module = archive
        .manifest()
        .expect("manifest")
        .unique_name()
        .expect("unique_name")
        .to_owned();
    let selection = libraries.inventory.inline_body_selection();
    let selected = selection.of_module(&module);
    assert!(
        selected.len() > 1,
        "the stdlib selects its inline functions"
    );

    let shared = SharedTrees::new(super::super::resident_budget::cache_budget());
    let first = shared
        .inline_declaration_trees(&archive)
        .expect("decode the component");
    let reopened = KlibArchive::open(&path).expect("reopen the Native stdlib");
    let again = shared
        .inline_declaration_trees(&reopened)
        .expect("the component again");
    assert!(Arc::ptr_eq(&first, &again));

    // Decoding the component without the metadata selection yields only functions that selection
    // names: the component lists inline declarations alone. (A selected declaration the component
    // does not serialize, such as an accessor, has no tree either way.)
    let decoded: crate::fx_hash::HashSet<_> = first
        .function_signatures()
        .filter_map(|signature| match signature {
            KlibIrSignature::Public(public) => Some(public.clone()),
            _ => None,
        })
        .collect();
    assert!(decoded.len() > 1);
    assert!(
        decoded.is_subset(selected),
        "{} decoded functions are not metadata-inline",
        decoded.difference(selected).count()
    );
}
