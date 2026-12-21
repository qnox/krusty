//! An anonymous object created by an `inline` function that another `inline` function calls is
//! regenerated once per expansion. kotlinc names the copy made for the inner call as a class of the
//! outer copy, and regenerates the second level of a three-deep chain as well.

use super::common;

const NAMES: &str = include_str!("box_regressions/multimodule/nestedInlineObjectNames.kt");

/// The library and the program that calls it, from the portable multimodule regression.
fn library_and_main() -> (String, String) {
    let modules = krusty::conformance::split_modules(NAMES).expect("a library and its consumer");
    let [library, main] = modules.as_slice() else {
        panic!("one library and its consumer")
    };
    let [(_, library)] = library.files.as_slice() else {
        panic!("the library file")
    };
    let [(_, main)] = main.files.as_slice() else {
        panic!("the consumer file")
    };
    (library.clone(), main.clone())
}

#[test]
fn nested_regenerated_objects_run_like_the_reference_compiler() {
    let (library, main) = library_and_main();
    let output = common::expect_box_run_against_ref("nested_inline_object_names", &library, &main)
        .expect("reference kotlinc is provisioned");
    assert_eq!(output, "OK");
}

#[test]
fn nested_regenerated_objects_are_the_reference_compilers_classes() {
    let (library, main) = library_and_main();
    let classes =
        common::classes_against_kotlinc_lib("NestedNames", &[("Lib.kt", library.as_str())], &main)
            .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

/// An object whose property initializer calls another same-module inline function. The callee's
/// compiled body holds the nested object's regeneration, so that callee is compiled first.
const MODULE: &str = include_str!("box_regressions/nestedInlineObjectInitializerCalls.kt");

#[test]
fn an_object_initialized_with_an_inline_call_of_one_module_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("Module.kt", MODULE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

#[test]
fn an_object_initialized_with_an_inline_call_of_one_module_runs() {
    common::expect_box_ok_with_stdlib(MODULE, "ModuleKt");
}
