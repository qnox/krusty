//! A suspending receiver of an inline call stays in its operand position, as in kotlinc: the
//! resumed value is stored straight into the inline function's receiver parameter, so the body
//! keeps the `nop` that follows the store and its locals sit where kotlinc puts them.
use super::common;

const SOURCE: &str = include_str!("box_regressions/SuspendingInlineReceiverStaysInPlace.kt");

#[test]
fn suspending_inline_receiver_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc(
        "SuspendingInlineReceiverStaysInPlace",
        SOURCE,
        "SuspendingInlineReceiverStaysInPlaceKt",
    );
}
