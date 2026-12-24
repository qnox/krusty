//! Bytecode parity against kotlinc for nested annotation default constructors and evaluation scopes.
//!
//! Instantiating an annotation with defaults emits those defaults into its `$annotationImpl`
//! `<init>(..., int, DefaultConstructorMarker)` stub even when a call supplies all arguments, so
//! nested annotation constructions inside any declaration default belong to every enclosing
//! construction's scope and nested annotation defaults preserve their own default stubs and masks.

use super::common;

const SOURCE: &str = include_str!("box_regressions/nestedAnnotationDefaultConstructors.kt");

const CROSS_FILE_SOURCE: &str =
    include_str!("box_regressions/nestedAnnotationDefaultsAcrossFiles.kt");

/// The files of the cross-file program, as the box corpus splits them.
fn cross_file_sources() -> Vec<(String, String)> {
    let (kotlin, java) = krusty::conformance::split_files(CROSS_FILE_SOURCE)
        .expect("the cross-file program is partitioned into files");
    assert!(java.is_empty());
    kotlin
        .into_iter()
        .map(|(stem, source)| (format!("{stem}.kt"), source))
        .collect()
}

const CROSS_MODULE_LIB: &str = r#"package lib

annotation class A()

annotation class B(val a: A = A())

annotation class C(val b: B = B())
"#;

const CROSS_MODULE_APP: &str = r#"package app

import lib.*

fun box(): String {
    val c = C()
    if (c.b.a != A()) return "Fail cross-module"
    return "OK"
}
"#;

#[test]
fn nested_annotation_default_constructors_match_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_module(&[(
        "NestedAnnotationDefaultConstructors.kt",
        SOURCE,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn nested_annotation_default_constructors_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("NestedAnnotationDefaultConstructors.kt", SOURCE)],
        "NestedAnnotationDefaultConstructors",
    );
}

// PLATFORM-SPECIFIC: compares JVM $annotationImpl bytecode and copied cross-file default source lines against kotlinc.
#[test]
fn cross_file_nested_annotation_default_constructors_match_kotlinc_bytes() {
    let owned = cross_file_sources();
    let files = owned
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let classes = common::classes_against_kotlinc_module(&files);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_files_with_stdlib(&files, "CrossFileNestedAnnotationDefaults");
}

// PLATFORM-SPECIFIC: compares JVM $annotationImpl bytecode built from dependency classfile AnnotationDefault metadata against kotlinc.
#[test]
fn cross_module_nested_annotation_default_constructors_match_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_lib(
        "App",
        &[("Lib.kt", CROSS_MODULE_LIB)],
        CROSS_MODULE_APP,
    )
    .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    assert_eq!(
        common::expect_box_run_against(
            "nested_annotation_default_constructors_across_modules",
            CROSS_MODULE_LIB,
            CROSS_MODULE_APP,
        )
        .as_deref(),
        Some("OK")
    );
}
