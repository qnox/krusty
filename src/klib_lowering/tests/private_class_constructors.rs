//! The constructors and members of a class private to its file, found from one of its members.

use super::*;
use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str =
    include_str!("../../../tests/fixtures/klib_private_class_constructors/Library.kt");

#[test]
fn a_member_of_a_file_private_class_names_the_constructors_and_bodies_of_its_class() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = std::env::temp_dir().join(format!(
        "krusty-private-class-constructors-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("Library.kt");
    std::fs::write(&source, LIBRARY).unwrap();
    let library = work.join("private-class-constructors");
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
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("fixture")),
        "leafDescription",
    );
    let [function] = symbols.callables.functions() else {
        panic!("one library function")
    };
    let callable = libraries
        .external_callable(function.callable.external_identity.expect("identity"))
        .expect("realized");
    let selected = callable.klib_body_callable().expect("signed function");
    let bodies = libraries.declaration_bodies();
    let emitted = crate::klib_lowering::emitted_body(bodies, selected.identity());
    let member = emitted
        .callables
        .iter()
        .find(|callee| match &callee.declaration {
            crate::libraries::KlibDeclarationSignature::Public(signature) => {
                signature.declaration().segments() == ["Mid".to_owned(), "describe".to_owned()]
            }
            _ => false,
        })
        .expect("the body calls a member of the private class");
    let constructors: Vec<Vec<String>> = bodies
        .declaring_class_constructors(member)
        .iter()
        .map(|constructor| match &constructor.declaration {
            crate::libraries::KlibDeclarationSignature::Public(signature) => {
                signature.declaration().segments().to_vec()
            }
            other => vec![format!("{other:?}")],
        })
        .collect();
    assert_eq!(
        constructors.len(),
        1,
        "one constructor of the private class: {constructors:?}"
    );
    // The class is lowered whole, so each member with a body is walked too: a file-local member
    // yields the callees its serialized body makes.
    let reached: Vec<_> = bodies
        .declaring_class_members(member)
        .into_iter()
        .filter(|identity| {
            matches!(
                identity.declaration,
                crate::libraries::KlibDeclarationSignature::FileLocal { .. }
            )
        })
        .map(|identity| {
            crate::klib_lowering::emitted_body(bodies, &identity)
                .callables
                .len()
        })
        .collect();
    assert!(
        reached.iter().any(|&callees| callees > 0),
        "a file-local member of the private class reaches its callees: {reached:?}"
    );
    // A member of the public superclass that no private class between it and the caller overrides
    // is inherited through them.
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "leafLabel");
    let [function] = symbols.callables.functions() else {
        panic!("one library function")
    };
    let callable = libraries
        .external_callable(function.callable.external_identity.expect("identity"))
        .expect("realized");
    let selected = callable.klib_body_callable().expect("signed function");
    let emitted = crate::klib_lowering::emitted_body(bodies, selected.identity());
    let inherited: Vec<_> = emitted
        .callables
        .iter()
        .filter_map(|callee| match &callee.declaration {
            crate::libraries::KlibDeclarationSignature::Public(signature) => {
                Some(signature.declaration().segments().to_vec())
            }
            _ => None,
        })
        .collect();
    assert!(
        inherited.contains(&vec!["Base".to_owned(), "label".to_owned()]),
        "the call names the public member it inherits through the private classes: {inherited:?}"
    );
    std::fs::remove_dir_all(work).unwrap();
}
