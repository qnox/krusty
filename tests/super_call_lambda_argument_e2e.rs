//! A lambda argument of a `super` call is shaped by the inherited member it calls, as the same
//! lambda of any other member call is.

use super::common;

#[test]
fn a_super_call_shapes_its_lambdas_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "superCallLambdaArguments",
        include_str!("box_regressions/superCallLambdaArguments.kt"),
        &[
            "Base",
            "Shape",
            "Shape$DefaultImpls",
            "Derived",
            "SuperCallLambdaArgumentsKt",
        ],
    );
}

#[test]
fn a_bad_super_call_lambda_is_reported_as_kotlinc_reports_it() {
    common::assert_errors_match_kotlinc(
        &[(
            "badSuperCallLambda.kt",
            "open class Base {\n\
             \u{20}   open fun apply1(f: (Int) -> Int): Int = f(1)\n\
             }\n\
             class Derived : Base() {\n\
             \u{20}   fun result(): Int = super.apply1 { \"x\" }\n\
             \u{20}   fun member(): Int = super.apply1 { it.nope }\n\
             \u{20}   fun unknown() = super.missing { it }\n\
             }\n",
        )],
        &[],
    );
}
