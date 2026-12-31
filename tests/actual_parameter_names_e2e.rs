//! `EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES`: an actual that renames the expect's value parameters.

use super::no_expect_for_actual_e2e::{assert_named_identical, named_split_reports};

#[test]
fn an_actual_function_with_other_parameter_names_is_named_expect_actual_incompatible_parameter_names(
) {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleParameterNames",
            &[(
                "common.kt",
                "expect fun answer(x: Int)\nexpect class Box {\n    fun get(x: Int)\n}\n",
            )],
            &[(
                "platform.kt",
                "actual fun answer(y: Int) {}\nactual class Box {\n    actual fun get(y: Int) {}\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
        ],
    );
}

/// Every difference of a pair is reported, the parameter names before the result type.
#[test]
fn a_pair_that_differs_in_names_and_result_reports_both() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleNamesAndResult",
            &[("common.kt", "expect fun answer(x: Int): Int\n")],
            &[("platform.kt", "actual fun answer(y: Int): String = \"\"\n")],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

#[test]
fn an_actual_that_keeps_its_expects_parameter_names_is_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedSameParameterNames",
        &[(
            "common.kt",
            "expect fun answer(x: Int, vararg rest: String)\nexpect fun Int.scale(by: Int): Int\n",
        )],
        &[(
            "platform.kt",
            "actual fun answer(x: Int, vararg rest: String) {}\nactual fun Int.scale(by: Int): Int = this * by\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(reference.is_empty(), "equal names are no incompatibility");
}
