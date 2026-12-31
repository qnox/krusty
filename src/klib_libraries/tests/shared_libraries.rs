//! Opening the same KLIB inputs twice shares one build of their declarations and bodies.

use std::sync::Arc;

use super::super::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use super::analysis::native_stdlib;
use crate::fir::ExternalCallableId;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty};

#[test]
fn the_same_inputs_share_one_build_and_another_role_builds_its_own() {
    let Some(first) = native_stdlib() else {
        return;
    };
    let second = native_stdlib().expect("the Native stdlib opens again");
    assert!(Arc::ptr_eq(&first.inventory, &second.inventory));
    assert!(Arc::ptr_eq(&first.bodies, &second.bodies));
    assert!(Arc::ptr_eq(&first.inline_bodies, &second.inline_bodies));
    assert!(Arc::ptr_eq(&first.references, &second.references));

    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
            .unwrap();
    let as_dependency = KlibLibraries::open(&[KlibLibraryInput::dependency(path.clone())])
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(!Arc::ptr_eq(&first.inventory, &as_dependency.inventory));
    let plain = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        path,
        KlibStdlibSemantics::Plain,
    )])
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(!Arc::ptr_eq(&first.inventory, &plain.inventory));
}

/// Compilations over one library set share what they derive from it, but not the body graph: the
/// facts a root gets are the ones its own walk reaches, whatever an earlier compilation walked.
#[test]
fn a_compilation_gets_the_body_facts_its_own_roots_reach() {
    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::WasmJs)
            .expect("the exact Wasm stdlib is provisioned");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        path,
        KlibStdlibSemantics::Wasm,
    )])
    .unwrap_or_else(|error| panic!("{error}"));
    let facts = |libraries: &KlibLibraries, identity: ExternalCallableId| {
        let selected = libraries.external_callable(identity).unwrap();
        let root = selected.klib_body_callable().expect("a serialized body");
        let facts = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
            libraries,
            libraries.declaration_bodies(),
            [root],
            &[],
        )
        .expect("the root has complete checked declarations");
        let mut edges = facts
            .member_edges()
            .keys()
            .map(|identity| format!("{identity:?}"))
            .collect::<Vec<_>>();
        edges.sort();
        let mut constructors = facts
            .reached_constructors()
            .iter()
            .map(|identity| format!("{identity:?}"))
            .collect::<Vec<_>>();
        constructors.sort();
        let mut members = facts
            .builtin_implementations()
            .keys()
            .map(|identity| identity.raw())
            .collect::<Vec<_>>();
        members.sort_unstable();
        (edges, constructors, members)
    };
    let progression = |libraries: &KlibLibraries| {
        let class = libraries
            .classifier(type_name("kotlin/ranges/CharProgression"))
            .expect("CharProgression declaration");
        let [constructor] = class.constructors.as_slice() else {
            panic!("one progression constructor")
        };
        constructor.external_identity.unwrap()
    };
    let coerce = |libraries: &KlibLibraries| {
        let symbols = libraries.symbols(
            SymbolNamespace::Package(type_name("kotlin/ranges")),
            "coerceAtLeast",
        );
        symbols
            .callables
            .functions()
            .iter()
            .find(|function| function.callable.params.as_slice() == [Ty::Int, Ty::Int])
            .and_then(|function| function.callable.external_identity)
            .expect("Int.coerceAtLeast")
    };

    let fresh = libraries.with_isolated_derived_state().for_compilation();
    let alone = facts(&fresh, coerce(&fresh));

    let shared = libraries.with_isolated_derived_state();
    let first = shared.for_compilation();
    let reached_first = facts(&first, progression(&first));
    let second = shared.for_compilation();
    let after = facts(&second, coerce(&second));

    assert!(
        reached_first.0.len() > alone.0.len() && reached_first.1.len() > alone.1.len(),
        "the first root must reach member edges and classes the second does not"
    );
    // A third compilation walks only kept records and gets what the second one derived.
    let third = shared.for_compilation();
    assert_eq!(facts(&third, coerce(&third)), after);

    // The fresh state numbered its declarations in another order, so compare members by count.
    assert_eq!(after.0, alone.0);
    assert_eq!(after.1, alone.1);
    assert_eq!(after.2.len(), alone.2.len());
}

/// What a body contributes to the walk is kept with the libraries: another compilation reaching the
/// same declarations derives no record again and freezes the same facts.
#[test]
fn a_later_compilation_reuses_each_walked_declaration() {
    let path =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::WasmJs)
            .expect("the exact Wasm stdlib is provisioned");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        path,
        KlibStdlibSemantics::Wasm,
    )])
    .unwrap_or_else(|error| panic!("{error}"))
    .with_isolated_derived_state();
    let walk = || {
        let compilation = libraries.for_compilation();
        let symbols = compilation.symbols(
            SymbolNamespace::Package(type_name("kotlin/collections")),
            "listOf",
        );
        let selected = symbols
            .callables
            .functions()
            .iter()
            .filter_map(|function| function.callable.external_identity)
            .filter_map(|identity| compilation.external_callable(identity))
            .collect::<Vec<_>>();
        let facts = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
            &compilation,
            compilation.declaration_bodies(),
            selected
                .iter()
                .filter_map(|selected| selected.klib_body_callable()),
            &[],
        )
        .expect("listOf has complete checked declarations");
        let kept = crate::compiler::checked_klib_bodies::kept_walk_records(&compilation);
        let mut edges = facts
            .member_edges()
            .iter()
            .map(|(identity, edge)| format!("{identity:?} {edge:?}"))
            .collect::<Vec<_>>();
        edges.sort();
        (kept, edges, facts.reached_constructors().len())
    };

    let first = walk();
    assert!(first.0 .0 > 0, "the walk keeps its declaration records");
    assert_eq!(walk(), first);
}
