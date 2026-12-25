//! A reference to a `const val` used as a function value reads the constant whatever value it is
//! bound to, as kotlinc's reference class does. The shared regression with the class comparison is
//! `constPropertyFunctionReference.kt`, carried by the line-number PR; this checks the program runs.

use super::common;

const SOURCE: &str = "object Constants {
    const val letter: Char = 'k'
}

var evaluations = 0

fun constants(): Constants {
    evaluations++
    return Constants
}

fun box(): String {
    val bound: () -> Char = constants()::letter
    val named: () -> Char = Constants::letter
    if (bound() != 'k' || named() != 'k') return \"FAIL\"
    return if (evaluations == 1) \"OK\" else \"FAIL: evaluations $evaluations\"
}
";

#[test]
fn a_function_valued_reference_to_a_const_property_runs() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "ConstPropertyReferenceRuns"),
        "OK"
    );
}
