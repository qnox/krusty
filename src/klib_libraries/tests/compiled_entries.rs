//! A function a compiler plugin transformed before its library serialized it is published under the
//! identity its library's IR declares it by, with the parameters the plugin appended.

use std::path::Path;

use super::*;
use crate::klib::KlibArchive;
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::{package_function_signature, MetadataClass, MetadataContainer};
use crate::metadata::klib_ir::tree::{KlibIrMember, KlibIrType};
use crate::metadata::klib_ir::{read_declaration_trees, KlibIrModuleTrees, KlibIrSignature};
use crate::metadata::semantic::{parse_package_fragment_checked, KotlinPackage};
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

fn fragments(
    partition: impl FnOnce(Vec<KotlinFunction>) -> Vec<Vec<KotlinFunction>>,
) -> Vec<super::super::inventory::ArchivePackageInput> {
    let archive = KlibArchive::open(&fixture()).expect("open the kotlinc fixture");
    let trees = read_declaration_trees(&archive).expect("decode the fixture's IR");
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(trees));
    let functions = archive
        .package_fragments()
        .into_iter()
        .filter(|fragment| fragment.package_fqname == "fixture.compose")
        .flat_map(|fragment| {
            let bytes = archive.read(&fragment.entry).expect("read the fragment");
            parse_package_fragment_checked(&bytes)
                .expect("decode its metadata")
                .functions
        })
        .collect();
    partition(functions)
        .into_iter()
        .map(|functions| super::super::inventory::ArchivePackageInput {
            segments: vec!["fixture".to_owned(), "compose".to_owned()],
            package: KotlinPackage {
                functions,
                ..KotlinPackage::default()
            },
            compiler_builtin_owner: false,
            internal_friend: false,
            module: Some("composable".to_owned()),
            intrinsic_platform: None,
            native_interop_library: false,
            compiled: compiled.clone(),
        })
        .collect()
}

#[test]
fn mismatched_compiled_entry_is_a_provider_error() {
    let fragments = fragments(|functions| {
        let mut plain = functions
            .into_iter()
            .find(|function| function.name == "Plain")
            .expect("compiled Plain declaration");
        // Change only the source declaration. The compiled function still takes Int.
        plain.params[0] = KotlinType::class("kotlin/String");
        vec![vec![plain]]
    });
    let error = super::super::inventory::sign_packages(fragments, &mut Default::default())
        .err()
        .expect("the only serialized Plain cannot authenticate the metadata declaration");
    assert_eq!(
        error.to_string(),
        "cannot sign KLIB declaration Plain in package `fixture.compose`: no unclaimed IR function of its declaration shape matches its compiled signature"
    );
}

#[test]
fn an_external_declaration_can_share_a_path_with_unclaimed_ir() {
    let fragments = fragments(|functions| {
        let mut external = functions
            .into_iter()
            .find(|function| function.name == "Plain")
            .expect("compiled Plain declaration");
        external.params[0] = KotlinType::class("kotlin/String");
        external.is_external = true;
        vec![vec![external]]
    });
    let signed = super::super::inventory::sign_packages(fragments, &mut Default::default())
        .expect("the metadata explicitly declares a target-supplied implementation");
    assert_eq!(signed.len(), 1);
}

#[test]
fn a_private_ir_member_at_the_same_path_does_not_claim_a_public_declaration() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_private_member/holder.klib");
    let archive = KlibArchive::open(&path).expect("open the kotlinc fixture");
    let holder = archive
        .package_fragments()
        .into_iter()
        .find_map(|fragment| {
            let bytes = archive.read(&fragment.entry).expect("read the fragment");
            parse_package_fragment_checked(&bytes)
                .expect("decode the fragment")
                .classes
                .remove("fixture/Holder")
        })
        .expect("read the fixture's Holder declaration");
    let mut declaration = holder
        .functions
        .into_iter()
        .find(|function| function.name == "make")
        .expect("read its private member");
    let package = ["fixture".to_owned()];
    let classes = [MetadataClass {
        name: "Holder",
        type_params: &holder.type_params,
        expect: holder.is_expect,
    }];
    let container = MetadataContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let trees = read_declaration_trees(&archive).expect("decode the fixture's IR");
    let signature = package_function_signature(container, &declaration).expect("sign private make");
    let (_, member) = trees
        .function(&KlibIrSignature::Public(signature))
        .expect("the producer puts the private member in the public signature table");
    assert_eq!(
        crate::metadata::semantic::declaration_visibility(member.base.flags),
        Visibility::Private
    );
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(trees));
    declaration.params[0] = KotlinType::class("kotlin/String");
    declaration.visibility = Visibility::Public;
    let entries = compiled
        .pair(container, &[declaration])
        .ok()
        .expect("a private declaration cannot compete for a public overload");
    let [None] = entries.as_slice() else {
        panic!("no compiled entry was claimed");
    };
}

#[test]
fn an_ir_only_plugin_function_does_not_compete_for_a_source_declaration() {
    let archive = KlibArchive::open(&fixture()).expect("open the kotlinc fixture");
    let mut trees = read_declaration_trees(&archive)
        .expect("decode the fixture's IR")
        .into_trees();
    let generated = trees
        .iter_mut()
        .find_map(|tree| {
            let KlibIrMember::Function(function) = &tree.declaration else {
                return None;
            };
            if tree.arena.function(*function).name == "Plain" {
                Some(tree.arena.function_mut(*function))
            } else {
                None
            }
        })
        .expect("the fixture declares Plain");
    generated.base.origin = "GENERATED[fixture.Plugin]".to_owned();
    let compiled = super::super::compiled_entries::CompiledEntries::of(std::sync::Arc::new(
        KlibIrModuleTrees::from_trees(trees).expect("index the changed IR"),
    ));
    let package = ["fixture".to_owned(), "compose".to_owned()];
    let container = MetadataContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    for parameter in ["kotlin/String", "kotlin/Int"] {
        let declaration = function("Plain", None, vec![KotlinType::class(parameter)]);
        let entries = compiled
            .pair(container, &[declaration])
            .ok()
            .expect("an unrelated IR-only generated entry is not source evidence");
        let [None] = entries.as_slice() else {
            panic!("no compiled entry was claimed");
        };
    }
}

#[test]
fn same_path_entries_are_claimed_across_package_fragments() {
    let fragments = fragments(|functions| {
        let compiled = functions
            .into_iter()
            .find(|function| function.name == "Plain")
            .expect("compiled Plain declaration");
        let mut metadata_only = compiled.clone();
        metadata_only.params[0] = KotlinType::class("kotlin/String");
        vec![vec![metadata_only], vec![compiled]]
    });
    let signed = super::super::inventory::sign_packages(fragments, &mut Default::default())
        .expect("the other fragment owns the only compiled Plain");
    assert_eq!(signed.len(), 2);
}

#[test]
fn split_kotlin_fragments_authenticate_each_compiled_overload() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_compose_split_entries/split.klib");
    let archive = KlibArchive::open(&fixture).expect("open the kotlinc fixture");
    let declarations = archive
        .package_fragments()
        .into_iter()
        .filter(|fragment| fragment.package_fqname == "fixture.splitcompiled")
        .map(|fragment| {
            let bytes = archive
                .read(&fragment.entry)
                .expect("read a package fragment");
            parse_package_fragment_checked(&bytes)
                .expect("read the source declarations")
                .functions
                .len()
        })
        .collect::<Vec<_>>();
    assert_eq!(declarations, [1, 1]);
    let trees = read_declaration_trees(&archive).expect("decode the fixture's IR");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(fixture)])
        .expect("all overloads in the package share their compiled candidates");
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("fixture/splitcompiled")),
        "pick",
    );
    let [first, second] = symbols.callables.functions() else {
        panic!("both source overloads are published");
    };
    for (overload, source_arity) in [(first, 0), (second, 1)] {
        let parameters = overload.semantic_params();
        let [callback] = parameters.as_ref() else {
            panic!("each source overload takes a callback");
        };
        let TyKind::Fun(callback) = callback.kind() else {
            panic!("the source parameter is a function type");
        };
        assert_eq!(callback.params.len(), source_arity);
        let realization = libraries
            .external_callable(
                overload
                    .callable
                    .external_identity
                    .expect("published identity"),
            )
            .expect("the provider answers for the published identity");
        assert_eq!(&*realization.synthetic_parameters, &[composer(), Ty::Int]);
        let Some(KlibDeclarationSignature::Public(signature)) = realization.declaration_signature
        else {
            panic!("the compiled entry has a public identity");
        };
        let (arena, compiled) = trees
            .function(&KlibIrSignature::Public(signature))
            .expect("kotlinc serialized this entry");
        let KlibIrType::Simple { arguments, .. } = arena.ty(compiled.regular_parameters[0].ty)
        else {
            panic!("the compiled callback has a classifier");
        };
        assert_eq!(arguments.len(), source_arity + 3);
    }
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
fn two_declarations_cannot_claim_one_compiled_identity() {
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
    let error = compiled
        .pair(container, &[int(), int()])
        .err()
        .expect("one compiled identity cannot be assigned to two declarations");
    assert_eq!(error.index, 1);
    assert_eq!(
        error.detail,
        "every matching compiled entry also matches another metadata declaration"
    );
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
