//! A reference to an intrinsic `String.plus` enters its line where kotlinc does.

use super::common;

const SOURCE: &str = include_str!("box_regressions/intrinsicFunctionReferenceLine.kt");

#[test]
fn an_intrinsic_reference_enters_its_line_at_the_string_builder() {
    common::byte_diff_against_kotlinc_cp(
        "IntrinsicReferenceLine",
        SOURCE,
        "IntrinsicReferenceLineKt$box$plus$1",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("the `String::plus` class differs from kotlinc: {diff}"));
}
