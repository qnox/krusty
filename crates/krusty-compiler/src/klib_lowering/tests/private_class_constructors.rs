//! The constructors and members of a class private to its file, found from one of its members.

use super::*;
use crate::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str =
    include_str!("../../../../../tests/fixtures/klib_private_class_constructors/Library.kt");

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
        .unwrap()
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
    let emitted = crate::klib_lowering::emitted_body(bodies, selected.identity()).unwrap();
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
                .expect("the body lowers")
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
    // `describe` calls the public `decorate` and the abstract `current` of its own class: that
    // slot is file-local to the library and has no body, so the unit dispatches through it.
    let [crate::libraries::KlibDeclarationSignature::Public(callee), slot] = &callees[..] else {
        panic!("a public callee and the abstract slot: {callees:?}")
    };
    assert_eq!(callee.declaration().segments(), ["decorate".to_owned()]);
    let crate::libraries::KlibDeclarationSignature::FileLocal { .. } = slot else {
        panic!("the abstract slot of the private class is file-local: {slot:?}")
    };
    // The member is a declaration of its file's tree.
    let members = bodies.declaring_class_members(member);
    assert!(bodies.function(&members[0]).is_some());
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
    // the supported compilers: the expected identity is read from the fixture instead. It is the
    // one constructor of `Mid`, found from the `Mid.describe` member the library body calls, which
    // does not depend on the chain walk under test.
    let [(_, chain)] = chains.as_slice() else {
        panic!("one constructor chain: {chains:?}")
    };
    let mid_describe = leaf_description_callables(&libraries)
        .into_iter()
        .find(|callee| segments(&callee.declaration) == path(["Mid", "describe"]))
        .expect("the body calls a member of the private class");
    let [mid_constructor] = bodies
        .declaring_class_constructors(&mid_describe)
        .into_iter()
        .collect::<Vec<_>>()
        .try_into()
        .expect("one constructor of the private class");
    assert_eq!(
        starts,
        vec![mid_constructor],
        "the chain starts at `Mid`'s constructor"
    );
    assert_eq!(
        chain,
        &vec![path(["Base", "<init>"]), path(["Any", "<init>"])]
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
    let emitted =
        crate::klib_lowering::emitted_body(bodies, selected.identity()).expect("the body lowers");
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

/// A member a class private to its file inherits from a public class of another library is a
/// fake override with a file-local signature. Its call links to the declaration the other library
/// serializes: the walk starts at the file-local signature, which names the file and so the class.
#[test]
fn a_member_a_file_private_class_inherits_from_another_library_links_to_its_declaration() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = std::env::temp_dir().join(format!(
        "krusty-private-class-inherited-provider-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&work).unwrap();
    let produce = |name: &str, source: &str, text: &str, dependency: Option<&std::path::Path>| {
        let path = work.join(format!("{name}.kt"));
        std::fs::write(&path, text).unwrap();
        let library = work.join(name);
        let mut command = std::process::Command::new(root.join("bin/kotlinc-native"));
        command
            .args(["-p", "library", "-nopack", "-o"])
            .arg(&library);
        if let Some(dependency) = dependency {
            command.arg("-l").arg(dependency);
        }
        let output = command
            .arg(&path)
            .output()
            .unwrap_or_else(|_| panic!("run exact Native KLIB producer for {source}"));
        assert!(
            output.status.success(),
            "producer of {source}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        library
    };
    let provider = produce(
        "provider",
        "Provider.kt",
        include_str!(
            "../../../../../tests/fixtures/klib_private_class_inherited_provider/Provider.kt"
        ),
        None,
    );
    let library = produce(
        "library",
        "Library.kt",
        include_str!(
            "../../../../../tests/fixtures/klib_private_class_inherited_provider/Library.kt"
        ),
        Some(&provider),
    );
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(provider),
        KlibLibraryInput::dependency(library),
    ])
    .unwrap();
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "renderLeaf");
    let [function] = symbols.callables.functions() else {
        panic!("one library function")
    };
    let callable = libraries
        .external_callable(function.callable.external_identity.expect("identity"))
        .expect("realized");
    let selected = callable.klib_body_callable().expect("signed function");
    let bodies = libraries.declaration_bodies();
    let render = crate::klib_lowering::emitted_body(bodies, selected.identity())
        .unwrap()
        .callables
        .iter()
        .find(|callee| segments(&callee.declaration) == ["Tree".to_owned(), "render".to_owned()])
        .cloned()
        .expect("the body calls a member of the private class");
    let module = render.module.clone();
    let calls: Vec<_> = bodies
        .declaring_class_members(&render)
        .iter()
        .filter_map(|member| bodies.function(member))
        .flat_map(|(arena, function)| {
            arena
                .call_symbols_in_body(function)
                .map(|symbol| symbol.signature.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    // `Tree` declares neither `tags` nor `current`: each call of them names a fake override by a
    // file-local signature no declaration of the library stands behind.
    let mut linked: Vec<Vec<String>> = calls
        .iter()
        .filter(|signature| {
            matches!(
                signature,
                crate::metadata::klib_ir::KlibIrSignature::FileLocal { .. }
            ) && bodies.module_local_function(&module, signature).is_none()
        })
        .map(|signature| {
            let Some(crate::metadata::klib_ir::KlibIrSignature::Public(provider)) = bodies
                .module_inherited_public_member(&module, signature)
                .unwrap()
            else {
                panic!("the inherited member links to a public declaration: {signature:?}")
            };
            assert_eq!(provider.package().segments(), ["provider".to_owned()]);
            provider.declaration().segments().to_vec()
        })
        .collect();
    linked.sort();
    linked.dedup();
    assert_eq!(
        linked,
        vec![
            vec!["Provider".to_owned(), "current".to_owned()],
            vec!["Provider".to_owned(), "tags".to_owned()]
        ]
    );
    std::fs::remove_dir_all(work).unwrap();
}
