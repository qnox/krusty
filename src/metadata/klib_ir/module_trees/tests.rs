use std::path::Path;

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

/// The library the exact Native producer builds from the body-local-function fixture, or `None`
/// where no distribution is provisioned.
fn body_local_function_library() -> Option<(KlibArchive, std::path::PathBuf)> {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    let Some(root) = root else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "KRUSTY_REQUIRE_KLIB is set but KRUSTY_KOTLIN_NATIVE is not"
        );
        return None;
    };
    let work = std::env::temp_dir().join(format!("krusty-body-local-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_body_local_function/Library.kt");
    let library = work.join("library");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run exact Native KLIB producer");
    assert!(
        output.status.success(),
        "producer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let archive = KlibArchive::open(&library).expect("the produced KLIB opens");
    Some((archive, work))
}

#[test]
fn a_function_local_to_a_body_is_not_a_file_local_declaration() {
    let Some((archive, work)) = body_local_function_library() else {
        return;
    };
    let lazy = open_declaration_trees(&archive).expect("the fixture indexes");
    let mut body_local = 0;
    for (index, slot) in lazy.slots.iter().enumerate() {
        let tree = lazy.tree(index).expect("the fixture's trees decode");
        let declared: Vec<_> = slot
            .facts
            .functions
            .iter()
            .map(|function| &function.signature)
            .collect();
        for function in &tree.arena.functions {
            let signature = &function.base.symbol.signature;
            if !matches!(signature, KlibIrSignature::FileLocal { .. }) {
                continue;
            }
            if declared.contains(&signature) {
                assert!(
                    lazy.file_local_declared_function(signature).is_some(),
                    "a declared file-local function answers: {signature:?}"
                );
            } else {
                body_local += 1;
                assert!(
                    lazy.file_local_declared_function(signature).is_none(),
                    "a function local to a body is refused: {signature:?}"
                );
            }
        }
    }
    assert!(
        body_local > 0,
        "the fixture declares a function local to a body"
    );
    std::fs::remove_dir_all(work).unwrap();
}
