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
    // The class is lowered whole, so each member with a body is walked too: the one member of the
    // private class that has a body, `Mid.describe`, is serialized file-local, and its one callee
    // is the public `decorate`.
    let edges: Vec<_> = bodies
        .declaring_class_members(member)
        .iter()
        .map(|identity| {
            let callees = crate::klib_lowering::emitted_body(bodies, identity)
                .callables
                .iter()
                .map(|callee| callee.declaration.clone())
                .collect::<Vec<_>>();
            (identity.declaration.clone(), callees)
        })
        .collect();
    let [(crate::libraries::KlibDeclarationSignature::FileLocal { .. }, callees)] = &edges[..]
    else {
        panic!("one file-local member of the private class: {edges:?}")
    };
    let [crate::libraries::KlibDeclarationSignature::Public(callee)] = &callees[..] else {
        panic!("one public callee: {callees:?}")
    };
    assert_eq!(callee.declaration().segments(), ["decorate".to_owned()]);
    // The member is a declaration of its file's tree.
    let members = bodies.declaring_class_members(member);
    assert!(bodies.function(&members[0]).is_some());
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
    assert_eq!(
        inherited,
        [vec!["Base".to_owned(), "label".to_owned()]],
        "the body's only callee is the public member it inherits through the private classes"
    );
    assert_eq!(
        emitted.callables.len(),
        1,
        "no callee but the inherited member: {:?}",
        emitted.callables
    );
    std::fs::remove_dir_all(work).unwrap();
}
