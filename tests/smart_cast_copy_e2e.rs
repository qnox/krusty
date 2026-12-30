//! A `val` copied from a value that smart casts proved to have several types keeps all of them,
//! in the declaring body and wherever it is captured.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const COPIES: &str = include_str!("box_regressions/SmartCastCopyKeepsEveryType.kt");

#[test]
fn a_copied_smart_cast_value_keeps_every_type() {
    expect_box_ok_with_stdlib(COPIES, "SmartCastCopy");
    expect_native_box(COPIES, "SmartCastCopy", "OK");
}
