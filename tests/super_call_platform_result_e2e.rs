//! A not-null boundary checks the enhanced result of a `super` call.

use super::common;

const SOURCE: &str = include_str!("box_regressions/superCallPlatformResult.kt");

#[test]
fn super_call_results_are_checked() {
    for class in ["Strings", "Numbers", "Stamp"] {
        common::byte_diff_against_kotlinc_cp(
            "SuperCallResult",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
