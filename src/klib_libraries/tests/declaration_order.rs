//! A declaration's position among external declarations does not depend on which was published first.

use super::super::fixtures::target_stdlib;
use super::super::KlibLibraries;
use crate::libraries::ExternalDeclarationOrder;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::type_name;

const NAMES: [&str; 8] = [
    "listOf",
    "mapOf",
    "setOf",
    "emptyList",
    "arrayListOf",
    "sequenceOf",
    "println",
    "lazy",
];

/// Publishes every overload of `NAMES` in the given order and returns each identity's order key,
/// in the order of the identities themselves.
fn order_in_identity_order(
    libraries: &KlibLibraries,
    names: &[&str],
) -> Vec<(u32, ExternalDeclarationOrder)> {
    let package = SymbolNamespace::Package(type_name("kotlin/collections"));
    let kotlin = SymbolNamespace::Package(type_name("kotlin"));
    let io = SymbolNamespace::Package(type_name("kotlin/io"));
    let mut published = Vec::new();
    for name in names {
        for namespace in [package, kotlin, io] {
            let symbols = libraries.symbols(namespace, name);
            for function in symbols.callables.functions() {
                let identity = function
                    .callable
                    .external_identity
                    .expect("a KLIB function carries an external identity");
                let realization = libraries
                    .external_callable(identity)
                    .expect("the identity is realized");
                let order = realization.declaration_order(identity);
                assert!(
                    matches!(order, ExternalDeclarationOrder::Klib(_)),
                    "a KLIB declaration orders by its module and signature"
                );
                published.push((identity.raw(), order));
            }
        }
    }
    published
}

#[test]
fn publishing_in_another_order_leaves_every_declarations_position_unchanged() {
    let Some(libraries) = target_stdlib(crate::compilation_target::CompilationTarget::WasmJs)
    else {
        return;
    };
    let forward = libraries.for_compilation();
    let backward = libraries.for_compilation();
    let reversed: Vec<&str> = NAMES.iter().rev().copied().collect();

    let mut first = order_in_identity_order(&forward, &NAMES);
    let mut second = order_in_identity_order(&backward, &reversed);
    assert!(!first.is_empty(), "the sample publishes declarations");

    // The numbers differ between the two histories; the order they stand for must not.
    assert_ne!(
        first.iter().map(|(raw, _)| *raw).collect::<Vec<_>>(),
        {
            let mut by_name = second.clone();
            by_name.sort_by(|left, right| left.1.cmp(&right.1));
            by_name.iter().map(|(raw, _)| *raw).collect::<Vec<_>>()
        },
        "the two histories must number the sample differently, or this test proves nothing"
    );
    first.sort_by(|left, right| left.1.cmp(&right.1));
    second.sort_by(|left, right| left.1.cmp(&right.1));
    first.dedup_by(|left, right| left.1 == right.1);
    second.dedup_by(|left, right| left.1 == right.1);
    let keys = |published: &[(u32, ExternalDeclarationOrder)]| {
        published
            .iter()
            .map(|(_, order)| order.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&first), keys(&second));
}
