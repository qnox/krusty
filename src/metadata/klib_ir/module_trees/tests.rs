use std::path::Path;

use super::super::tree_decoding::class_scan::DeclaredClass;
use super::*;
use crate::klib::KlibArchive;

fn fixture() -> KlibArchive {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_signatures/signatures.klib");
    KlibArchive::open(&path).expect("the signature fixture KLIB opens")
}

#[test]
fn opening_a_module_decodes_no_tree() {
    let lazy = open_declaration_trees(&fixture()).expect("the fixture indexes");
    assert!(lazy.tree_count() > 0);
    assert_eq!(lazy.decoded_tree_count(), 0);
    assert!(lazy.decode_failure().is_none());
}

#[test]
fn the_index_names_the_functions_an_eager_decode_declares() {
    let archive = fixture();
    let lazy = open_declaration_trees(&archive).expect("the fixture indexes");
    let eager = read_declaration_trees(&archive).expect("the fixture decodes");
    let mut indexed: Vec<_> = lazy.function_signatures().cloned().collect();
    let mut decoded: Vec<_> = eager.function_signatures().cloned().collect();
    indexed.sort_by_key(|signature| format!("{signature:?}"));
    decoded.sort_by_key(|signature| format!("{signature:?}"));
    assert_eq!(indexed, decoded);
    assert_eq!(
        lazy.decoded_tree_count(),
        0,
        "listing names decodes nothing"
    );
}

#[test]
fn a_function_lookup_decodes_only_its_own_tree() {
    let archive = fixture();
    let lazy = open_declaration_trees(&archive).expect("the fixture indexes");
    let eager = read_declaration_trees(&archive).expect("the fixture decodes");
    let signature = lazy
        .function_signatures()
        .next()
        .expect("the fixture declares a function")
        .clone();
    let (_, function) = lazy.function(&signature).expect("the function resolves");
    let (_, expected) = eager.function(&signature).expect("the function resolves");
    assert_eq!(function.base.symbol, expected.base.symbol);
    assert_eq!(lazy.decoded_tree_count(), 1);
}

#[test]
fn the_structure_scan_agrees_with_the_decoded_tree_for_every_declaration() {
    let lazy = open_declaration_trees(&fixture()).expect("the fixture indexes");
    for (index, slot) in lazy.slots.iter().enumerate() {
        let tree = lazy.tree(index).expect("the fixture's trees decode");
        assert_eq!(slot.facts, declaration_facts::of_tree(tree), "tree {index}");
    }
    assert_eq!(lazy.decoded_tree_count(), lazy.tree_count());
}

#[test]
fn a_tree_that_fails_to_decode_reports_when_asked_and_leaves_the_others_answering() {
    let lazy = open_declaration_trees(&fixture()).expect("the fixture indexes");
    assert!(lazy.tree_count() > 1, "the fixture has several trees");
    let failed = lazy
        .slots
        .iter()
        .position(|slot| !slot.facts.functions.is_empty())
        .expect("a tree declares a function");
    let signature = lazy.slots[failed].facts.functions[0].signature.clone();
    lazy.slots[failed]
        .decoded
        .set(Err(KlibIrDecodeError::malformed(
            DECLARATIONS,
            0,
            "corrupt declaration",
        )))
        .expect("nothing decoded the tree yet");
    assert!(lazy.function(&signature).is_none());
    let failure = lazy.decode_failure().expect("the failure is reported");
    assert!(failure.to_string().contains("corrupt declaration"));
    let other = (0..lazy.tree_count())
        .find(|index| *index != failed)
        .expect("another tree");
    assert!(lazy.tree(other).is_some());
}

#[test]
fn the_structure_answers_whether_a_function_is_inline_as_its_decoded_tree_does() {
    let archive = fixture();
    let lazy = open_declaration_trees(&archive).expect("the fixture indexes");
    let eager = read_declaration_trees(&archive).expect("the fixture decodes");
    let signatures: Vec<_> = lazy.function_signatures().cloned().collect();
    assert!(!signatures.is_empty());
    for signature in &signatures {
        let (_, function) = eager.function(signature).expect("the function decodes");
        assert_eq!(
            lazy.is_inline_function(signature),
            Some(function.base.flags & crate::metadata::function_flags::IS_INLINE != 0),
            "{signature:?}"
        );
    }
    assert_eq!(
        lazy.decoded_tree_count(),
        0,
        "the answer comes from the structure"
    );
}

#[test]
fn a_function_of_the_fixture_without_defaults_is_answered_from_the_structure() {
    let archive = fixture();
    let lazy = open_declaration_trees(&archive).expect("the fixture indexes");
    let eager = read_declaration_trees(&archive).expect("the fixture decodes");
    let signatures: Vec<_> = lazy.function_signatures().cloned().collect();
    assert!(!signatures.is_empty());
    for signature in &signatures {
        let (_, function) = eager.function(signature).expect("the function decodes");
        let decoded = function
            .regular_parameters
            .iter()
            .any(|parameter| parameter.default_value.is_some());
        assert_eq!(
            lazy.has_parameter_defaults(signature),
            Some(decoded),
            "{signature:?}"
        );
    }
    assert_eq!(
        lazy.decoded_tree_count(),
        0,
        "the answer comes from the structure"
    );
}

/// The class scan follows the decoder's fields on its own, so it is held to the full decode of
/// every declaration of both components of a real stdlib.
#[test]
fn the_class_scan_finds_the_classes_every_decoded_tree_declares() {
    let Some(path) =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
    else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "KRUSTY_REQUIRE_KLIB is set but no Kotlin/Native stdlib KLIB is provisioned"
        );
        return;
    };
    let archive = KlibArchive::open(&path).expect("the Native stdlib opens");
    let components = [
        ("ordinary", open_declaration_trees(&archive)),
        (
            "prepared inline",
            open_inlinable_declaration_trees_where(&archive, |_| true),
        ),
    ];
    for (component, module) in components {
        let module = module.expect("the component indexes");
        let source = module.source.as_ref().expect("an opened module has tables");
        let mut found = 0;
        for (index, slot) in module.slots.iter().enumerate() {
            let bytes = source
                .declaration(slot.file, slot.declaration)
                .expect("the declaration was indexed from these tables");
            let mut scanned = source
                .with_file(slot.file, |tables| declared_classes(tables, bytes))
                .expect("the declaration scans");
            let tree = module.tree(index).expect("the declaration decodes");
            let mut decoded: Vec<_> = tree
                .arena
                .classes
                .iter()
                .map(|class| DeclaredClass {
                    symbol: class.base.symbol.clone(),
                    public_supertypes: class
                        .supertypes
                        .iter()
                        .filter_map(|&ty| tree.arena.public_class(ty))
                        .cloned()
                        .collect(),
                })
                .collect();
            scanned.sort_by_key(|class| format!("{class:?}"));
            decoded.sort_by_key(|class| format!("{class:?}"));
            assert_eq!(scanned, decoded, "{component} tree {index}");
            found += decoded.len();
        }
        assert!(found > 0, "the {component} component declares classes");
    }
}

/// Every body can declare a class, so the answer covers the ones nothing has decoded, and reading
/// it keeps no tree.
#[test]
fn the_local_class_supertypes_of_a_component_are_read_without_building_a_tree() {
    let Some(path) =
        crate::toolchain::kotlin_stdlib_klib(crate::compilation_target::CompilationTarget::Native)
    else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "KRUSTY_REQUIRE_KLIB is set but no Kotlin/Native stdlib KLIB is provisioned"
        );
        return;
    };
    let archive = KlibArchive::open(&path).expect("the Native stdlib opens");
    let lazy = open_inlinable_declaration_trees_where(&archive, |_| true).expect("indexes");
    let mut scanned = lazy.local_class_supertypes().to_vec();
    assert_eq!(lazy.decoded_tree_count(), 0);

    let eager = read_inlinable_declaration_trees(&archive).expect("decodes");
    let mut decoded: Vec<_> = eager
        .local_classes()
        .flat_map(|(arena, class)| {
            class
                .supertypes
                .iter()
                .filter_map(|&ty| arena.public_class(ty))
                .cloned()
        })
        .collect();
    scanned.sort_by_key(|class| format!("{class:?}"));
    decoded.sort_by_key(|class| format!("{class:?}"));
    assert!(!decoded.is_empty(), "the component extends public classes");
    assert_eq!(scanned, decoded);
    assert!(lazy.decode_failure().is_none());
}
