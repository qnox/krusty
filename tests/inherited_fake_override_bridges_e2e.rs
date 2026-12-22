//! Inheritance deduplication for JVM bridge methods: subclasses that inherit a bridge
//! implementation as a fake override reuse the superclass bridge rather than re-emitting it,
//! across same-file, multi-file, and multi-module superclasses, while overriding subclasses still
//! emit their own bridges.

use super::common;

const FIXTURE: &str = include_str!("box_regressions/inheritedFakeOverrideBridges.kt");
const DIAMOND_FIXTURE: &str =
    include_str!("box_regressions/genericInterfaceDiamondFakeOverrideBridges.kt");
const VALUE_CLASS_FIXTURE: &str =
    include_str!("box_regressions/valueClassInheritedFakeOverrideBridges.kt");
const MULTI_FILE_FIXTURE: &str =
    include_str!("box_regressions/multimodule/multiFileInheritedFakeOverrideBridges.kt");
const MULTI_FILE_INTERNAL_FIXTURE: &str = include_str!(
    "box_regressions/multimodule/multiFileInternalPropertyAndGenericDelegationBridges.kt"
);
const MULTI_MODULE_FIXTURE: &str =
    include_str!("box_regressions/multimodule/multiModuleInheritedFakeOverrideBridges.kt");
const MULTI_FILE_DEPENDENCY_DEFAULT_HOLDER_FIXTURE: &str =
    include_str!("box_regressions/multimodule/multiFileDependencyDefaultHolderSuperclass.kt");

fn split_base_and_sub(fixture: &str) -> (String, String) {
    let (files, java) = krusty::conformance::split_files(fixture).expect("// FILE: blocks");
    assert!(java.is_empty());
    let [(base_stem, base), (sub_stem, sub)] = files.as_slice() else {
        panic!("expected two Kotlin files, found {}", files.len());
    };
    assert_eq!((base_stem.as_str(), sub_stem.as_str()), ("base", "sub"));
    (base.clone(), sub.clone())
}

#[test]
fn same_file_inherited_fake_override_bridges_match_kotlinc() {
    assert_eq!(
        common::expect_box_run_with_stdlib(FIXTURE, "InheritedFakeOverrideBridges"),
        "OK"
    );
    let classes = [
        "C", "D", "D2", "SubSame", "DSubSame", "PMid", "PSub", "CG", "DG", "CP", "DP", "NumMid",
        "NumSub", "AbsMid", "AbsSub",
    ];
    for class in classes {
        common::byte_diff_against_kotlinc_cp(
            "InheritedFakeOverrideBridges",
            FIXTURE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn generic_interface_diamond_fake_override_bridges_match_kotlinc() {
    assert_eq!(
        common::expect_box_run_with_stdlib(
            DIAMOND_FIXTURE,
            "GenericInterfaceDiamondFakeOverrideBridges"
        ),
        "OK"
    );
    for class in ["CG", "DG2", "CP", "DP2"] {
        common::byte_diff_against_kotlinc_cp(
            "GenericInterfaceDiamondFakeOverrideBridges",
            DIAMOND_FIXTURE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn multi_file_inherited_fake_override_bridges_match_kotlinc() {
    let (base, sub) = split_base_and_sub(MULTI_FILE_FIXTURE);
    let sources = [("base.kt", base.as_str()), ("sub.kt", sub.as_str())];
    assert_eq!(
        common::compile_and_run_files_with_stdlib(&sources),
        Some("OK".to_string())
    );
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn multi_file_internal_property_and_generic_delegation_bridges_match_kotlinc() {
    let (base, sub) = split_base_and_sub(MULTI_FILE_INTERNAL_FIXTURE);
    let sources = [("base.kt", base.as_str()), ("sub.kt", sub.as_str())];
    assert_eq!(
        common::compile_and_run_files_with_stdlib(&sources),
        Some("OK".to_string())
    );
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn multi_module_inherited_fake_override_bridges_match_kotlinc() {
    let modules =
        krusty::conformance::split_modules(MULTI_MODULE_FIXTURE).expect("// MODULE: blocks");
    let [lib_mod, main_mod] = modules.as_slice() else {
        panic!("expected two modules, found {}", modules.len());
    };
    assert_eq!(
        (lib_mod.name.as_str(), main_mod.name.as_str()),
        ("lib", "main")
    );
    assert_eq!(lib_mod.files.len(), 1);
    assert_eq!(main_mod.files.len(), 1);
    let lib = &lib_mod.files[0].1;
    let main = &main_mod.files[0].1;
    assert_eq!(
        common::expect_box_run_against_kotlinc(lib, main),
        Some("OK".to_string())
    );
    let classes = common::classes_against_kotlinc_lib("Main", &[("lib.kt", lib)], main)
        .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn value_class_inherited_fake_override_bridges_match_kotlinc() {
    let src = common::portable_sources::for_jvm(VALUE_CLASS_FIXTURE);
    assert_eq!(
        common::expect_box_run_with_stdlib(&src, "ValueClassFakeOverrideBridges"),
        "OK"
    );
    for class in ["CZ", "DZ", "DZ2", "CZNull", "DZNull"] {
        common::byte_diff_against_kotlinc_cp(
            "ValueClassFakeOverrideBridges",
            &src,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn multi_file_dependency_default_holder_superclass_matches_kotlinc() {
    let modules = krusty::conformance::split_modules(MULTI_FILE_DEPENDENCY_DEFAULT_HOLDER_FIXTURE)
        .expect("// MODULE: blocks");
    let [lib_mod, main_mod] = modules.as_slice() else {
        panic!("expected two modules, found {}", modules.len());
    };
    assert_eq!(
        (lib_mod.name.as_str(), main_mod.name.as_str()),
        ("lib", "main")
    );
    assert_eq!(lib_mod.files.len(), 1);
    assert_eq!(main_mod.files.len(), 2);
    let lib = &lib_mod.files[0].1;
    let base = common::portable_sources::for_jvm(&main_mod.files[0].1);
    let sub = common::portable_sources::for_jvm(&main_mod.files[1].1);
    let lib_out = common::kotlinc_lib::kotlinc_lib_out_with(
        &[("lib.kt", lib.as_str())],
        &["-jvm-default=disable".to_string()],
    )
    .expect("reference kotlinc compiles the -jvm-default=disable library");
    let sources = [("base.kt", base.as_str()), ("sub.kt", sub.as_str())];
    assert_eq!(
        common::compile_and_run_box_files(
            &sources,
            &[lib_out.clone(), common::stdlib_jar()],
            Some(&common::jdk_modules()),
        ),
        Some("OK".to_string())
    );
    let classes = common::classes_against_kotlinc_module_cp(&sources, &[lib_out]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
