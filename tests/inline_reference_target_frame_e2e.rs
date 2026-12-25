//! A callable reference to an inline function that is passed to an inline lambda parameter is
//! inlined as an adapter. From Kotlin 2.5 the adapter opens a frame of its own,
//! `$i$f$<enclosing function>$<target>`, ahead of the lambda's `$i$a` marker, which moves up one
//! slot; a plain target opens none.
use super::common;

const SOURCE: &str = include_str!("box_regressions/InlineReferenceTargetFrame.kt");

#[test]
fn inline_reference_target_frame_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc(
        "InlineReferenceTargetFrame",
        SOURCE,
        "Registry",
    );
}
