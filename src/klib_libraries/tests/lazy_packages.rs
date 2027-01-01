//! A package is decoded and loaded when something first asks for it, with the outcome an eager
//! loading of every package would have had.

use std::io::{Cursor, Write};
use std::sync::Arc;

use super::super::inventory::{ArchiveIndex, ArchiveRole, PackageInventory};
use super::super::{KlibLibraries, KlibLibraryInput};
use crate::klib::write::KlibWriter;
use crate::klib::KlibArchive;
use crate::metadata::builder::FnMeta;
use crate::metadata::klib_fragment::{package_fragment, KlibFileMembers};
use crate::metadata::semantic::parse_package_fragment_checked;
use crate::symbol_source::SymbolSource;
use crate::types::{type_name, Ty};

fn fragment(function: &str) -> Vec<u8> {
    package_fragment(
        &["fixture"],
        &KlibFileMembers {
            file_name: "lib.kt".to_owned(),
            functions: vec![FnMeta::plain(
                function,
                vec![("x".into(), Ty::Int)],
                Ty::String,
            )],
            properties: Vec::new(),
            constants: Vec::new(),
            aliases: Vec::new(),
        },
        &[],
        true,
    )
}

/// The bytes of a KLIB named `module` holding `fragments` in each of its packages.
fn klib_bytes(module: &str, packages: &[(&str, Vec<Vec<u8>>)]) -> Arc<[u8]> {
    let mut writer = KlibWriter::native_test_fixture(module);
    for (package, fragments) in packages {
        for fragment in fragments {
            writer.add_fragment(package, fragment.clone());
        }
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (entry, bytes) in writer.entries() {
        zip.start_file(entry, zip::write::SimpleFileOptions::default())
            .expect("open an entry");
        zip.write_all(&bytes).expect("write an entry");
    }
    zip.finish()
        .expect("finish the fixture")
        .into_inner()
        .into()
}

fn location(module: &str) -> String {
    format!("embedded/{module}.klib")
}

fn index(module: &str, bytes: Arc<[u8]>) -> ArchiveIndex {
    let archive = Arc::new(
        KlibArchive::open_bytes(location(module).as_ref(), bytes, false)
            .expect("the fixture opens"),
    );
    ArchiveIndex::of(
        &archive,
        &ArchiveRole {
            library: location(module).into(),
            module: module.to_owned(),
            compiler_builtin_owner: false,
            internal_friend: false,
            intrinsic_platform: None,
            native_interop_library: false,
        },
    )
}

fn published(inventory: &PackageInventory, package: &str, name: &str) -> usize {
    inventory.functions(type_name(package), name).count()
}

#[test]
fn a_corrupt_fragment_is_reported_when_its_package_is_first_needed() {
    let corrupt = vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    let archive = index(
        "damaged",
        klib_bytes(
            "damaged",
            &[
                ("fixture", vec![fragment("f")]),
                ("damaged", vec![corrupt.clone()]),
            ],
        ),
    );
    let inventory = PackageInventory::of_archives([&archive]);
    assert_eq!(inventory.package_failure(), None);

    assert_eq!(published(&inventory, "fixture", "f"), 1);
    assert_eq!(inventory.package_failure(), None);

    assert_eq!(published(&inventory, "damaged", "f"), 0);
    let Err(error) = parse_package_fragment_checked(&corrupt) else {
        panic!("the fixture is corrupt");
    };
    assert_eq!(
        inventory.package_failure(),
        Some(format!(
            "cannot decode KLIB metadata fragment default/linkdata/package_damaged/0_damaged.knm of {}: {error}",
            location("damaged")
        ))
    );
}

#[test]
fn a_package_is_loaded_once_for_every_input_set_that_includes_its_archive() {
    let archive = Arc::new(index(
        "shared",
        klib_bytes("shared", &[("fixture", vec![fragment("f")])]),
    ));
    let first = PackageInventory::of_archives([&*archive]);
    let second = PackageInventory::of_archives([&*archive]);
    let loaded = |inventory: &PackageInventory| {
        inventory
            .functions(type_name("fixture"), "f")
            .next()
            .expect("the function is published") as *const _
    };
    assert!(std::ptr::eq(loaded(&first), loaded(&second)));
}

#[test]
fn two_archives_of_one_module_never_reach_publication() {
    let input = |bytes: Arc<[u8]>, name: &str| {
        KlibLibraryInput::dependency(location(name).into()).with_archive_bytes(bytes)
    };
    let error = match KlibLibraries::open(&[
        input(
            klib_bytes("repeated", &[("fixture", vec![fragment("f")])]),
            "first",
        ),
        input(
            klib_bytes("repeated", &[("fixture", vec![fragment("f")])]),
            "second",
        ),
    ]) {
        Ok(_) => panic!("two archives of one module are refused"),
        Err(error) => error,
    };
    assert_eq!(
        error.to_string(),
        "KLIB libraries 0 and 1 both claim module repeated"
    );
}

#[test]
fn a_declaration_is_found_by_name_before_anything_loaded_its_package() {
    let alias = crate::metadata::klib_fragment::package_fragment(
        &["lazy_probe"],
        &crate::metadata::klib_fragment::KlibFileMembers {
            file_name: "aliases.kt".into(),
            functions: Vec::new(),
            properties: Vec::new(),
            constants: Vec::new(),
            aliases: vec![crate::metadata::builder::TypeAliasMeta {
                name: "ProbeAlias".into(),
                formals: Vec::new(),
                expansion: Ty::String,
                visibility: crate::types::Visibility::Public,
                expansion_spelling: Default::default(),
                decl_order: 0,
                nested: false,

                annotations: Default::default(),
            }],
        },
        &[],
        true,
    );
    let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(location("probe").into())
        .with_archive_bytes(klib_bytes("probe", &[("lazy_probe", vec![alias])]))])
    .expect("the fixture opens");
    let record = libraries.symbols(
        crate::symbol_source::SymbolNamespace::Package(type_name("lazy_probe")),
        "ProbeAlias",
    );
    assert_eq!(record.classifier_name, Some(type_name("kotlin/String")));
    assert!(matches!(
        record.classifier_declaration,
        Some(crate::libraries::ClassifierDeclaration::TypeAlias(_))
    ));
}

#[test]
fn a_failed_package_load_is_kept_for_every_input_set_that_includes_its_archive() {
    let archive = index(
        "kept_damaged",
        klib_bytes("kept_damaged", &[("kept", vec![vec![0xff; 6]])]),
    );
    assert_eq!(archive.recorded_failures(), [None]);

    let first = PackageInventory::of_archives([&archive]);
    assert_eq!(published(&first, "kept", "f"), 0);
    let recorded = archive.recorded_failures();
    let Some(Some(failure)) = recorded.first() else {
        panic!("the first input set records the failure with the archive");
    };

    let second = PackageInventory::of_archives([&archive]);
    assert_eq!(published(&second, "kept", "f"), 0);
    let kept = archive.recorded_failures();
    let Some(Some(again)) = kept.first() else {
        panic!("the failure stays recorded");
    };
    assert!(
        Arc::ptr_eq(failure, again),
        "the second input set reads the recorded failure instead of loading the fragment again"
    );
    assert_eq!(second.package_failure().as_deref(), Some(&**failure));
}
