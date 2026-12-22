//! The constructors and members of a class private to its file, found from one of its members.

use super::*;
use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str =
    include_str!("../../../tests/fixtures/klib_private_class_constructors/Library.kt");

/// The library the producer builds from [`LIBRARY`], opened with the Native stdlib.
fn private_class_library(
    root: &std::path::Path,
    name: &str,
) -> (KlibLibraries, std::path::PathBuf) {
    let work = std::env::temp_dir().join(format!("krusty-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("Library.kt");
    std::fs::write(&source, LIBRARY).unwrap();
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
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .unwrap();
    (libraries, work)
}

/// The dependency callables the body of the library function `leafDescription` names.
fn leaf_description_callables(
    libraries: &KlibLibraries,
) -> Vec<crate::libraries::KlibDependencyCallable> {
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
    crate::klib_lowering::emitted_body(libraries.declaration_bodies(), selected.identity())
        .callables
        .clone()
}

/// A declaration's identity as segments, or its debug form for a file-local one.
fn segments(declaration: &crate::libraries::KlibDeclarationSignature) -> Vec<String> {
    match declaration {
        crate::libraries::KlibDeclarationSignature::Public(signature) => {
            signature.declaration().segments().to_vec()
        }
        other => vec![format!("{other:?}")],
    }
}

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

#[test]
fn the_constructor_chain_of_a_file_private_class_reaches_the_public_superclass() {
    let Some(root) = distribution_root() else {
        return;
    };
    let (libraries, work) = private_class_library(&root, "private-class-chain");
    let bodies = libraries.declaration_bodies();
    let mut chains: Vec<(Vec<String>, Vec<Vec<String>>)> = Vec::new();
    let mut starts = Vec::new();
    for member in leaf_description_callables(&libraries) {
        for constructor in
            std::iter::once(member.clone()).chain(bodies.declaring_class_constructors(&member))
        {
            let chain = crate::klib_lowering::delegated_constructor_chain(bodies, &constructor);
            if !chain.is_empty() {
                starts.push(constructor.clone());
                chains.push((
                    segments(&constructor.declaration),
                    chain
                        .iter()
                        .map(|link| segments(&link.declaration))
                        .collect(),
                ));
            }
        }
    }
    chains.sort();
    chains.dedup();
    // `Mid` is private to its file, so its constructor is a file-local declaration of the
    // library: the chain walks from it through the public `Base` to `Any`.
    let path = |names: [&str; 2]| names.map(str::to_owned).to_vec();
    // The slot is numbered by the Kotlin compiler that built the fixture, so it differs between
    // the supported compilers: the constructor is identified as the one file-local declaration.
    let [(constructor, chain)] = chains.as_slice() else {
        panic!("one constructor chain: {chains:?}")
    };
    let [slot] = constructor.as_slice() else {
        panic!("a file-local constructor has one segment: {constructor:?}")
    };
    assert!(
        slot.starts_with("FileLocal { file: 0, slot: "),
        "the private class's constructor is file-local: {slot}"
    );
    // Which declaration that slot is does not depend on the compiler's numbering: the library
    // serializes it as `Mid`'s constructor, the private class that takes the one `tag` argument
    // (`Leaf`'s takes none), and the chain below starts at `Base`, which only `Mid` extends.
    let [start] = starts.as_slice() else {
        panic!("one starting constructor: {starts:?}")
    };
    let crate::libraries::KlibDeclarationSignature::FileLocal { file, slot } = start.declaration
    else {
        panic!("the starting constructor is file-local: {start:?}")
    };
    let (_, declared) = bodies
        .module_local_function(
            &start.module,
            &crate::metadata::klib_ir::KlibIrSignature::FileLocal { file, slot },
        )
        .expect("the library serializes the file-local constructor");
    assert!(
        declared.constructor && declared.regular_parameters.len() == 1,
        "the file-local constructor takes `Mid`'s one `tag` parameter"
    );
    assert_eq!(
        chain,
        &vec![path(["Base", "<init>"]), path(["Any", "<init>"])]
    );
    std::fs::remove_dir_all(work).unwrap();
}
