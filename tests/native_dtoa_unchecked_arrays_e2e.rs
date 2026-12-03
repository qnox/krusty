//! Native's `kotlin.internal.dtoa` routines read and write their `IntArray`, `LongArray` and
//! `DoubleArray` scratch storage through unchecked runtime accessors. Floating-point rendering
//! conversion is the observable behavior: it must match kotlinc on the JVM.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

#[test]
fn floating_point_to_string_goes_through_the_unchecked_array_accessors() {
    let source = include_str!("box_regressions/FloatingPointToString.kt");
    expect_box_ok_with_stdlib(source, "FloatingPointToString");
    expect_native_box(source, "FloatingPointToString", "OK");
}
