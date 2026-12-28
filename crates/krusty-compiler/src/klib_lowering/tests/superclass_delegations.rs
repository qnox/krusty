//! The superclass constructors the local classes of a library body delegate to. The dependency
//! prewalks ask each one the linker's delegation-role question, so the emitted body must list them
//! apart from the constructors the body allocates.

use super::*;
use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str =
    include_str!("../../../../../tests/fixtures/klib_superclass_delegations/Library.kt");

fn delegations_of(libraries: &KlibLibraries, function: &str) -> Vec<(Vec<String>, Vec<String>)> {
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), function);
    let [function] = symbols.callables.functions() else {
        panic!("one library function `{function}`")
    };
    let callable = libraries
        .external_callable(
            function
                .callable
                .external_identity
                .expect("a KLIB function carries its provider identity"),
        )
        .expect("the provider realizes the function");
    let selected = callable.klib_body_callable().expect("signed function");
    crate::klib_lowering::emitted_body(libraries.declaration_bodies(), selected.identity())
        .unwrap()
        .superclass_delegations
        .iter()
        .map(|target| match &target.declaration {
            crate::libraries::KlibDeclarationSignature::Public(signature) => (
                signature.package().segments().to_vec(),
                signature.declaration().segments().to_vec(),
            ),
            other => panic!("a public superclass constructor, found {other:?}"),
        })
        .collect()
}

#[test]
fn a_local_class_superclass_delegation_is_listed_apart_from_allocations() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = std::env::temp_dir().join(format!(
        "krusty-superclass-delegations-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("Library.kt");
    std::fs::write(&source, LIBRARY).unwrap();
    let library = work.join("superclass-delegations");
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
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .unwrap();
    let segments = |path: &[&str]| path.iter().map(|segment| (*segment).to_owned()).collect();
    assert_eq!(
        delegations_of(&libraries, "objectValue"),
        vec![(segments(&["fixture"]), segments(&["Base", "<init>"]))]
    );
    assert_eq!(
        delegations_of(&libraries, "localValue"),
        vec![(segments(&["fixture"]), segments(&["Base", "<init>"]))]
    );
    std::fs::remove_dir_all(work).unwrap();
}
