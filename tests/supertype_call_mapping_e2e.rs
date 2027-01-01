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
fn an_overloaded_supertype_call_missing_arguments_reports_candidates_like_kotlinc() {
    assert_reported_like_kotlinc(
        "open class M(a: Int) { constructor(a: String, b: Int) : this(b) }\nclass A8 : M()\n",
    );
}

#[test]
fn a_library_exception_supertype_call_with_too_many_arguments_reports_candidates_like_kotlinc() {
    assert_reported_like_kotlinc("class D1 : Exception(1, 2, 3)\n");
}

#[test]
fn an_overloaded_supertype_call_with_distinct_missing_names_reports_candidates_like_kotlinc() {
    assert_reported_like_kotlinc(
        "open class M(a: Int) { constructor(s: String, b: Int) : this(b) }\nclass A8 : M()\n",
    );
}

#[test]
fn an_overloaded_supertype_call_with_excess_arguments_reports_candidates_like_kotlinc() {
    assert_reported_like_kotlinc(
        "open class N(a: Int) { constructor(a: Int, b: Int) : this(a) }\nclass A9 : N(1, 2, 3)\n",
    );
}

#[test]
fn an_object_overloaded_supertype_call_reports_candidates_like_kotlinc() {
    assert_reported_like_kotlinc(
        "open class M(a: Int) { constructor(a: String, b: Int) : this(b) }\nobject O : M()\n",
    );
}

#[test]
fn a_supertype_call_with_an_unknown_named_argument_reports_at_the_name() {
    assert_reported_like_kotlinc("open class B(val i: Int)\nclass A : B(j = 1)\n");
}
