//! An implicit not-null assertion over the receiver of an inline call is that call's own
//! parameter store. The enclosing `use` keeps its receiver in the first free slot, as kotlinc does,
//! instead of reserving it below the inner inline body's temporaries. Classes are compared byte for
//! byte with kotlinc's.

use super::common;

const SLOTS: &str =
    include_str!("box_regressions/inlineReceiverSlotUnderInlineConsumedAssertion.kt");

#[test]
fn inline_consumed_receiver_assertion_does_not_reserve_the_enclosing_slot() {
    common::assert_classes_identical_to_kotlinc(
        "InlineReceiverSlot",
        SLOTS,
        &["InlineReceiverSlotKt"],
    );
}
