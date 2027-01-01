//! A value class written up to `Any` and cast straight back is read as a direct cast.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassCastThroughAny.kt");

#[test]
fn a_round_trip_through_any_checks_what_a_direct_cast_checks() {
    common::byte_diff_against_kotlinc_cp(
        "ValueClassCastThroughAny",
        SOURCE,
        "ValueClassCastThroughAnyKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("the facade differs from kotlinc: {diff}"));
}
