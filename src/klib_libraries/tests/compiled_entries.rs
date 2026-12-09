//! A function a compiler plugin transformed before its library serialized it is published under the
//! identity its library's IR declares it by, with the parameters the plugin appended.

use std::path::Path;

use super::*;
use crate::klib::KlibArchive;
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::MetadataContainer;
use crate::metadata::klib_ir::{read_declaration_trees, KlibIrSignature};
use crate::types::Ty;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/klib_compose/composable.klib")
}

struct Published {
    signature: KlibDeclarationSignature,
    synthetic: Box<[Ty]>,
    composable: Vec<bool>,
    scheme: Option<Box<str>>,
}

fn pre_2_4_fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/klib_compose/composable_pre24.klib")
}

fn published_in(name: &str) -> Published {
    published_from(&fixture(), name)
}

fn published_from(library: &Path, name: &str) -> Published {
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(library.to_path_buf())])
        .expect("the fixture opens");
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture/compose")), name);
    let [function] = symbols.callables.functions() else {
        panic!("one {name}");
    };
    let realization = libraries
        .external_callable(function.callable.external_identity.expect("published"))
        .expect("the provider answers for the identity it assigned");
    Published {
        signature: realization
            .declaration_signature
            .expect("a KLIB declaration has its signature"),
        synthetic: realization.synthetic_parameters,
        composable: realization.composable_parameters.as_slice().to_vec(),
        scheme: realization.target_scheme,
    }
}

fn published_all(name: &str) -> Vec<(KlibDeclarationSignature, Box<[Ty]>)> {
    let libraries =
        KlibLibraries::open(&[KlibLibraryInput::dependency(fixture())]).expect("the fixture opens");
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture/compose")), name);
    symbols
        .callables
        .functions()
        .iter()
        .map(|function| {
            let realization = libraries
                .external_callable(function.callable.external_identity.expect("published"))
                .expect("the provider answers for the identity it assigned");
            (
                realization
                    .declaration_signature
                    .expect("a KLIB declaration has its signature"),
                realization.synthetic_parameters,
            )
        })
        .collect()
}

fn published(name: &str) -> (KlibDeclarationSignature, Box<[Ty]>) {
    let published = published_in(name);
    (published.signature, published.synthetic)
}

fn composer() -> Ty {
    Ty::nullable(Ty::obj("androidx/compose/runtime/Composer"))
}

#[test]
fn a_composable_is_published_under_the_signature_its_ir_declares() {
    let trees = read_declaration_trees(&KlibArchive::open(&fixture()).expect("open"))
        .expect("the fixture's IR decodes");
    for name in ["Greeting", "Plain", "Host", "Item", "Scoped", "ordinary"] {
        let (KlibDeclarationSignature::Public(signature), _) = published(name) else {
            panic!("{name} has a public signature");
        };
        assert!(
            trees
                .function(&KlibIrSignature::Public(signature))
                .is_some(),
            "{name}: the IR declares the identity the provider published"
        );
    }
}

#[test]
fn the_parameters_a_plugin_appended_are_published_in_order() {
    assert_eq!(&*published("Greeting").1, &[composer(), Ty::Int, Ty::Int]);
    assert_eq!(&*published("Plain").1, &[composer(), Ty::Int]);
}

#[test]
fn a_function_typed_parameter_the_plugin_rewrote_is_still_paired() {
    assert_eq!(&*published("Host").1, &[composer(), Ty::Int]);
    assert_eq!(&*published("Item").1, &[composer(), Ty::Int, Ty::Int]);
}

#[test]
fn a_function_taking_a_composable_callback_is_paired_without_appended_parameters() {
    assert!(published("Run").1.is_empty());
}

#[test]
fn a_function_the_plugin_left_alone_appends_nothing() {
    assert!(published("ordinary").1.is_empty());
}

#[test]
fn a_composable_function_typed_parameter_is_published_as_composable() {
    assert_eq!(published_in("Host").composable, [true]);
    assert_eq!(published_in("Item").composable, [false, true]);
    // The flags follow the callee's parameter index, which counts context parameters first.
    assert_eq!(published_in("Scoped").composable, [false, true]);
    assert!(published_in("Plain").composable.iter().all(|flag| !flag));
}

#[test]
fn the_applier_scheme_the_plugin_recorded_is_published() {
    assert_eq!(published_in("Targeted").scheme.as_deref(), Some("[x]"));
    assert_eq!(published_in("Host").scheme.as_deref(), Some("[0[0]]"));
    assert_eq!(published_in("Plain").scheme, None);
}

#[test]
fn callbacks_of_different_shapes_pair_with_their_own_compiled_entry() {
    let trees = read_declaration_trees(&KlibArchive::open(&fixture()).expect("open"))
        .expect("the fixture's IR decodes");
    let overloads = published_all("Pick");
    assert_eq!(overloads.len(), 2);
    let mut identities = Vec::new();
    for (signature, synthetic) in overloads {
        assert_eq!(&*synthetic, &[composer(), Ty::Int]);
        let KlibDeclarationSignature::Public(signature) = signature else {
            panic!("a public signature");
        };
        assert!(trees
            .function(&KlibIrSignature::Public(signature.clone()))
            .is_some());
        identities.push(signature);
    }
    assert_ne!(identities[0], identities[1]);
}

#[test]
fn a_vararg_composable_is_paired() {
    assert_eq!(&*published("Many").1, &[composer(), Ty::Int]);
}

#[test]
fn suspend_callbacks_of_different_shapes_pair_with_their_own_compiled_entry() {
    let trees = read_declaration_trees(&KlibArchive::open(&fixture()).expect("open"))
        .expect("the fixture's IR decodes");
    let overloads = published_all("Later");
    assert_eq!(overloads.len(), 2);
    let mut identities = Vec::new();
    for (signature, synthetic) in overloads {
        assert_eq!(&*synthetic, &[composer(), Ty::Int]);
        let KlibDeclarationSignature::Public(signature) = signature else {
            panic!("a public signature");
        };
        assert!(trees
            .function(&KlibIrSignature::Public(signature.clone()))
            .is_some());
        identities.push(signature);
    }
    assert_ne!(identities[0], identities[1]);
}

#[test]
fn a_function_the_library_does_not_declare_keeps_its_own_signature() {
    let archive = KlibArchive::open(&fixture()).expect("open");
    let trees = read_declaration_trees(&archive).expect("the fixture's IR decodes");
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(trees));
    let package = vec!["fixture".to_owned(), "compose".to_owned()];
    let container = MetadataContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    let declared = function("Plain", None, vec![KotlinType::class("kotlin/Int")]);
    let undeclared = function("Plain", None, vec![KotlinType::class("kotlin/String")]);
    let entries = compiled
        .pair(container, &[declared, undeclared])
        .ok()
        .expect("the String overload is declared by metadata alone");
    assert!(entries[0].is_some());
    assert!(entries[1].is_none());
}

#[test]
fn a_function_with_several_equally_good_compiled_entries_has_no_pairing() {
    let archive = KlibArchive::open(&fixture()).expect("open");
    let trees = read_declaration_trees(&archive).expect("the fixture's IR decodes");
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(trees));
    let package = vec!["fixture".to_owned(), "compose".to_owned()];
    let container = MetadataContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    // Two declarations that are the same function claim the one compiled entry between them.
    let int = || function("Plain", None, vec![KotlinType::class("kotlin/Int")]);
    let entries = compiled
        .pair(container, &[int(), int()])
        .ok()
        .expect("each is the other's only candidate");
    assert_eq!(entries.iter().flatten().count(), 1);
}

#[test]
fn a_function_only_metadata_declares_keeps_its_own_signature() {
    let archive = KlibArchive::open(&fixture()).expect("open");
    let trees = read_declaration_trees(&archive).expect("the fixture's IR decodes");
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(trees));
    let package = vec!["fixture".to_owned(), "compose".to_owned()];
    let container = MetadataContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    let absent = function("Absent", None, vec![KotlinType::class("kotlin/Int")]);
    let entries = compiled
        .pair(container, &[absent])
        .ok()
        .expect("no IR function of that name is left to be its compiled entry");
    assert!(entries[0].is_none());
}

/// Compiled by Kotlin 2.3.20 and its Compose plugin against Compose runtime 1.9.0, which serialize
/// an annotation's arguments split by receiver and value, where Kotlin 2.4 writes one flat list.
#[test]
fn a_pre_2_4_library_publishes_the_same_pairing_and_applier_scheme() {
    let library = pre_2_4_fixture();
    assert_eq!(
        &*published_from(&library, "Plain").synthetic,
        &[composer(), Ty::Int]
    );
    assert_eq!(
        published_from(&library, "Targeted").scheme.as_deref(),
        Some("[x]")
    );
    assert_eq!(
        published_from(&library, "Host").scheme.as_deref(),
        Some("[0[0]]")
    );
    assert_eq!(published_from(&library, "Plain").scheme, None);
    let trees = read_declaration_trees(&KlibArchive::open(&library).expect("open"))
        .expect("the fixture's IR decodes");
    let KlibDeclarationSignature::Public(signature) =
        published_from(&library, "Targeted").signature
    else {
        panic!("a public signature");
    };
    let (_, function) = trees
        .function(&KlibIrSignature::Public(signature))
        .expect("the IR declares Targeted");
    assert!(
        function.base.annotations.iter().any(|annotation| matches!(
            annotation.access.arguments,
            crate::metadata::klib_ir::tree::KlibIrArguments::Split { .. }
        )),
        "the fixture uses the split argument layout"
    );
}
