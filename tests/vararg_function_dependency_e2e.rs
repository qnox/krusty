//! A lambda or callable reference packed into a `vararg` of function type that a dependency
//! declares takes the element's function type, as one declared in source does.
//!
//! PLATFORM-SPECIFIC: Kotlin/Wasm declines a call to this dependency member for a reason of its own
//! (a `toString` of `kotlin.Any` reaching an object another file creates), so the shared
//! `tests/box_regressions/varargOfFunctionTypeTakesAdaptedReferences.kt` keeps to source members.

use super::common;

const DEPENDENCY_MEMBER: &str = r#"
fun box(): String {
    val compared = compareValuesBy("a", "bb", { it.length }, String::length)
    if (compared >= 0) return "dependency: " + compared
    val tied = compareValuesBy("ab", "cd", { it.length }, String::length)
    return if (tied == 0) "OK" else "tied: " + tied
}
"#;

#[test]
fn a_dependency_vararg_of_function_type_takes_lambdas_and_references() {
    common::expect_box_same_as_kotlinc(DEPENDENCY_MEMBER, "VarargFunctionDependency");
}
