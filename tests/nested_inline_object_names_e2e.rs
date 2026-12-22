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

/// A literal that reads an inline parameter of its enclosing function (`mapped`'s `step`), handed
/// to a nested inline call whose object holds a nested object. The compiled body of each level is
/// regenerated into its caller, the nested object as a class of the copy (`$1$1`).
const SOURCE_CHAIN: &str = include_str!("box_regressions/nestedInlineSourceChain.kt");

#[test]
fn a_literal_reading_an_inline_parameter_regenerates_like_the_reference_compiler() {
    let classes = common::classes_against_kotlinc_module(&[("SourceChain.kt", SOURCE_CHAIN)]);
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
fn a_literal_reading_an_inline_parameter_runs() {
    common::expect_box_ok_with_stdlib(SOURCE_CHAIN, "SourceChainKt");
}

/// A SAM lambda written in a `crossinline` literal of an inline function (`convert`'s
/// `produce { }`) is a class of that function. Each call site regenerates it with the object the
/// literal is spliced into, as a class of the copy (`box$$inlined$convert$1$1`).
const LAMBDA_IN_LITERAL: &str =
    include_str!("box_regressions/nestedInlineLambdaInCrossinlineLiteral.kt");

#[test]
fn a_lambda_in_a_crossinline_literal_regenerates_like_the_reference_compiler() {
    let classes =
        common::classes_against_kotlinc_module(&[("LambdaInLiteral.kt", LAMBDA_IN_LITERAL)]);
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
fn a_lambda_in_a_crossinline_literal_runs() {
    common::expect_box_ok_with_stdlib(LAMBDA_IN_LITERAL, "LambdaInLiteralKt");
}

/// A SAM lambda written in a `crossinline` literal outside any inline function is a class, as the
/// reference compiler writes it: the regenerated object cannot reach an `invokedynamic`'s private
/// implementation method in the caller.
const SAM_IN_LITERAL: &str = include_str!("box_regressions/nestedInlineSamInCrossinlineLiteral.kt");

#[test]
fn a_sam_lambda_in_a_crossinline_literal_regenerates_like_the_reference_compiler() {
    let classes = common::classes_against_kotlinc_module(&[("SamInLiteral.kt", SAM_IN_LITERAL)]);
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
fn a_sam_lambda_in_a_crossinline_literal_runs() {
    common::expect_box_ok_with_stdlib(SAM_IN_LITERAL, "SamInLiteralKt");
}
