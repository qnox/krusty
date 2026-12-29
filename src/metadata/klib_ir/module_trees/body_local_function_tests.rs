//! A function local to a body is not a file-local declaration of the module tree.

use super::*;
use crate::klib::KlibArchive;
use std::path::Path;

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
