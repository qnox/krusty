//! Prepared-inline trees of the Native stdlib are shared per archive generation, whatever the input
//! set selects.

use std::sync::Arc;

use super::super::shared_trees::SharedTrees;
use super::analysis::native_stdlib;
use super::implementation_inventory::implementation_inventory;
use crate::klib::KlibArchive;
use crate::libraries::{InlineKind, KlibDeclarationSignature};
use crate::metadata::klib_ir::KlibIrSignature;
use crate::symbol_source::SymbolSource as _;

#[test]
fn prepared_inline_trees_are_shared_per_generation() {
    if native_stdlib().is_none() {
        return;
    }
    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
            .unwrap();
    let archive = KlibArchive::open(&path).expect("the Native stdlib opens");
    assert!(archive.has_inlinable_ir());

    let shared = SharedTrees::new(super::super::resident_budget::cache_budget());
    let first = shared
        .inline_declaration_trees(&archive)
        .expect("decode the component");
    let reopened = KlibArchive::open(&path).expect("reopen the Native stdlib");
    let again = shared
        .inline_declaration_trees(&reopened)
        .expect("the component again");
    assert!(Arc::ptr_eq(&first, &again));

    let decoded = first
        .function_signatures()
        .filter(|signature| matches!(signature, KlibIrSignature::Public(_)))
        .count();
    assert!(decoded > 1, "the component serializes inline functions");
    assert_eq!(
        first.decoded_tree_count(),
        0,
        "opening the component and listing its functions decodes no tree"
    );
    assert!(
        first
            .function_signatures()
            .all(|signature| first.is_inline_function(signature) == Some(true)),
        "every prepared function is an inline function, answered from the structure"
    );
    assert_eq!(first.decoded_tree_count(), 0);
}

#[test]
fn every_public_function_of_the_prepared_inline_component_is_declared_inline_by_metadata() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
            .unwrap();
    let archive = KlibArchive::open(&path).expect("the Native stdlib opens");
    let shared = SharedTrees::new(super::super::resident_budget::cache_budget());
    let component = shared
        .inline_declaration_trees(&archive)
        .expect("decode the component");

    let inline: std::collections::HashSet<KlibDeclarationSignature> =
        implementation_inventory(&libraries)
            .into_keys()
            .filter(|identity| {
                libraries
                    .external_callable_by_dependency(identity)
                    .is_some_and(|(_, realization)| realization.callable.inline != InlineKind::None)
            })
            .map(|identity| identity.declaration)
            .collect();
    let mut undeclared: Vec<_> = component
        .function_signatures()
        .filter_map(|signature| match signature {
            KlibIrSignature::Public(public) => Some(public),
            _ => None,
        })
        .filter(|public| !inline.contains(&KlibDeclarationSignature::Public((*public).clone())))
        .map(|public| format!("{public:?}"))
        .collect();
    undeclared.sort();
    assert_eq!(undeclared, Vec::<String>::new());
}
