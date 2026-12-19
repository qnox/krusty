//! Where a value class's `constructor-impl$default` maps its lines, against kotlinc.
//!
//! A value class's constructor is realized as the static `constructor-impl`, and an omitted
//! argument is filled by its `constructor-impl$default(…, int, DefaultConstructorMarker)`. kotlinc
//! builds that stub like any function's: its entry and the closing call stand on the constructor's
//! own line (the primary's `constructor` keyword or its parameter list's `(`, a secondary's
//! `constructor` keyword), and each masked fill on its default expression's line.
//! `constructor-impl` itself records no line.
//!
//! krusty emitted the primary's stub with no `LineNumberTable` at all, and a secondary's without
//! its default expressions' lines.

use super::common;

/// The fixture's line numbers are part of what kotlinc's class files record.
const SOURCE: &str =
    include_str!("box_regressions/omittedConstructorArgumentsTakeTheirDefaults.kt");

#[test]
fn the_default_stub_maps_the_constructor_and_its_defaults() {
    common::assert_classes_identical_to_kotlinc(
        "ConstructorDefaultLines",
        &common::portable_sources::for_jvm(SOURCE),
        &["SameLine", "OwnLines", "Secondary"],
    );
}
