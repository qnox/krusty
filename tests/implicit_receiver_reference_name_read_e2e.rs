//! `::member.name` on an implicit receiver reads the declaration's name, as kotlinc does, without
//! creating the reference or its class.
use super::common;

const SOURCE: &str = include_str!("box_regressions/implicitReceiverReferenceNameRead.kt");

#[test]
fn implicit_receiver_name_reads_create_no_reference_class_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Names.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn implicit_receiver_name_reads_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "implicit_receiver_reference_name_read");
}

const LAMBDA_SOURCE: &str =
    include_str!("box_regressions/implicitLambdaReceiverReferenceNameRead.kt");

#[test]
fn a_lambda_reading_an_outer_receivers_name_captures_nothing_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Lambda.kt", LAMBDA_SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

const BOUND_VALUES: &str = include_str!("box_regressions/referenceNameReadBoundValues.kt");

#[test]
fn bound_values_of_name_reads_are_read_as_the_release_reads_them() {
    let classes = common::classes_against_kotlinc_module(&[("Bound.kt", BOUND_VALUES)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn bound_values_of_name_reads_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(BOUND_VALUES, "reference_name_read_bound_values");
}

#[test]
fn an_anonymous_function_takes_no_label_from_its_call_like_kotlinc() {
    const MAIN: &str = "fun <T> apply1(value: T, block: T.() -> String): String = value.block()\n\
\n\
fun labelled(): String = apply1(\"x\", fun String.(): String = this@apply1)\n";
    let result = common::compiler_diagnostics(&[("Main.kt", MAIN)], &[]);
    common::expect_identical_rejection(&result, "a call's label on an anonymous function");
}

const LOCAL_CAPTURES: &str = include_str!("box_regressions/referenceNameReadLocalCaptures.kt");

#[test]
fn local_functions_and_classes_capture_name_read_values_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Captures.kt", LOCAL_CAPTURES)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn local_functions_and_classes_with_name_reads_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(LOCAL_CAPTURES, "reference_name_read_local_captures");
}
