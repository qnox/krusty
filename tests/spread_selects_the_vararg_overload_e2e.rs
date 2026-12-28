//! A spread argument selects the vararg declaration, also where a result type is inferred from the
//! call and a one-element overload would accept the array as its element.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/spreadSelectsTheVarargOverload.kt");

#[test]
fn the_spread_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "SpreadSelectsTheVarargOverload");
}
