//! A class property whose accessor is `inline` records that in the accessor's flag word.
//!
//! kotlinc sets `isInline` (bit 8) in `Property.getter_flags` / `setter_flags` for `inline val`,
//! `inline var` and an `inline` accessor, for member properties and member-extension properties
//! alike. krusty wrote the plain accessor word.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inlineAccessorMetadataFlags.kt");

#[test]
fn inline_accessors_record_the_inline_bit_as_kotlinc_does() {
    common::assert_class_matches_kotlinc("InlineAccessorMetadataFlags", SOURCE, "Holder");
    common::expect_box_same_as_kotlinc(SOURCE, "InlineAccessorMetadataFlagsRun");
}
