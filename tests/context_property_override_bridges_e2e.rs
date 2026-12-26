//! Context-parameterized property overrides derive JVM bridges matching `kotlinc` for plain and
//! member-extension properties, both within one module and across a compiled dependency.

use super::common;

const SAME_MODULE_SRC: &str = include_str!("box_regressions/contextPropertyOverrideBridges.kt");
const CROSS_MODULE_SRC: &str =
    include_str!("box_regressions/multimodule/contextPropertyOverrideBridgesCrossModule.kt");
const CROSS_MODULE_VALUE_CLASS_SRC: &str = include_str!(
    "box_regressions/multimodule/contextPropertyOverrideBridgesValueClassCrossModule.kt"
);

/// The library and consumer sources of a two-module shared program, each carrying the program's
/// language directive the way `kotlinc` is given it.
fn library_and_main(program: &str) -> (String, String) {
    let program = program.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let modules = krusty::conformance::split_modules(&program).expect("a library and its consumer");
    let [library, main] = modules.as_slice() else {
        panic!("one library and its consumer")
    };
    let [(_, library)] = library.files.as_slice() else {
        panic!("the library file")
    };
    let [(_, main)] = main.files.as_slice() else {
        panic!("the consumer file")
    };
    let directive = "// LANGUAGE: +ContextParameters\n";
    (
        format!("{directive}{library}"),
        format!("{directive}{main}"),
    )
}

fn assert_identical_classes(
    stem: &str,
    src: &str,
    classes: &[&str],
    cp_jars: &[std::path::PathBuf],
) {
    let args = common::language_directives::kotlinc_args(src);
    for class in classes {
        let comparison =
            common::compare_with_kotlinc_plugin(stem, src, class, cp_jars, "25", &args)
                .expect("reference kotlinc is provisioned");
        assert_eq!(
            comparison.krusty_bytes, comparison.reference_bytes,
            "{stem}/{class} bytecode differs from kotlinc:\n--- krusty ---\n{}\n--- kotlinc ---\n{}",
            comparison.krusty, comparison.reference
        );
    }
}

#[test]
fn same_module_context_property_override_bridges_match_kotlinc() {
    assert_identical_classes(
        "ContextPropertyOverrideSame",
        SAME_MODULE_SRC,
        &["Base", "Child", "ContextPropertyOverrideSameKt"],
        &[common::stdlib_jar()],
    );
    common::expect_box_same_as_kotlinc(SAME_MODULE_SRC, "ContextPropertyOverrideSame");
}

#[test]
fn cross_module_context_property_override_bridges_match_kotlinc() {
    let (cross_lib, cross_main) = library_and_main(CROSS_MODULE_SRC);
    let library = common::kotlinc_library(&cross_lib).expect("reference kotlinc is provisioned");
    assert_identical_classes(
        "ContextPropertyOverrideCross",
        &cross_main,
        &["Child"],
        &[common::stdlib_jar(), library],
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(&cross_lib, &cross_main),
        Some("OK".to_string())
    );
}

#[test]
fn cross_module_value_class_context_property_override_matches_kotlinc() {
    let (value_lib, value_main) = library_and_main(CROSS_MODULE_VALUE_CLASS_SRC);
    let library = common::kotlinc_library(&value_lib).expect("reference kotlinc is provisioned");
    assert_identical_classes(
        "ContextPropertyOverrideValueClass",
        &value_main,
        &["IdSlots"],
        &[common::stdlib_jar(), library],
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(&value_lib, &value_main),
        Some("OK".to_string())
    );
}
