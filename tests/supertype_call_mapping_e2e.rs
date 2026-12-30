//! A supertype constructor call whose arguments map onto no constructor reports the mapping
//! failure at the call, as any other constructor call does.

use super::common;

fn assert_reported_like_kotlinc(source: &str) {
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn a_supertype_call_missing_an_argument_names_the_parameter() {
    assert_reported_like_kotlinc("open class B(val i: Int)\nclass A : B()\n");
}

#[test]
fn a_supertype_call_with_too_many_arguments_names_the_constructor() {
    assert_reported_like_kotlinc("open class B(val i: Int)\nclass A : B(1, 2)\n");
}

#[test]
fn a_supertype_call_with_an_unknown_named_argument_reports_at_the_name() {
    assert_reported_like_kotlinc("open class B(val i: Int)\nclass A : B(j = 1)\n");
}
