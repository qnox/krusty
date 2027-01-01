//! A spread argument selects a Java static's vararg overload when a signature is inferred.
// PLATFORM-SPECIFIC: the overloads are declared by the JDK.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/spreadSelectsTheJavaVarargOverload.kt");

#[test]
fn the_java_spread_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "SpreadSelectsTheJavaVarargOverload");
}
