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
    let mut all = published_all(name);
    assert_eq!(all.len(), 1, "one {name}");
    all.remove(0)
}

fn composer() -> Ty {
    Ty::nullable(Ty::obj("androidx/compose/runtime/Composer"))
}

#[test]
fn a_composable_is_published_under_the_signature_its_ir_declares() {
    let trees = read_declaration_trees(&KlibArchive::open(&fixture()).expect("open"))
        .expect("the fixture's IR decodes");
    for name in ["Greeting", "Plain", "Host", "Item", "ordinary"] {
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

/// A constructor whose `@Composable` function-typed parameter the plugin widened is published under
/// the identity its library's IR declares, not the one its metadata mangles to.
#[test]
fn a_constructor_taking_a_composable_callback_is_published_under_its_ir_identity() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_compose/composable_constructor.klib");
    let trees = read_declaration_trees(&KlibArchive::open(&library).expect("open"))
        .expect("the fixture's IR decodes");
    let declared = trees
        .function_signatures()
        .filter_map(|signature| match signature {
            KlibIrSignature::Public(public)
                if public.declaration().segments() == ["Holder", "<init>"] =>
            {
                Some(public.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [declared] = declared.as_slice() else {
        panic!("the IR declares one constructor of Holder");
    };
    let libraries =
        KlibLibraries::open(&[KlibLibraryInput::dependency(library)]).expect("the fixture opens");
    let contract = libraries
        .klib_body_class_contract(type_name("fixture/compose/Holder"))
        .expect("Holder's class contract");
    assert_eq!(contract.primary_constructor.as_ref(), Some(declared));
}
