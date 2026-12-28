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
