//! A bound reference to the intrinsic `String.plus` holds its receiver where kotlinc does.

use super::common;

const SOURCE: &str = include_str!("box_regressions/boundPlusReferenceReceiver.kt");

#[test]
fn a_bound_intrinsic_reference_reads_its_receiver_before_the_string_builder() {
    common::byte_diff_against_kotlinc_cp(
        "BoundPlusReference",
        SOURCE,
        "BoundPlusReferenceKt$box$plus$1",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("the bound `String::plus` class differs from kotlinc: {diff}"));
}
