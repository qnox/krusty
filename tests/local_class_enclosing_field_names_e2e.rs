use super::common;

// Several separately captured enclosing instances number their fields as kotlinc does; the box
// suite compares this program's classes byte for byte.
#[test]
fn separately_captured_enclosing_instances_are_read_from_their_own_fields() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/LocalClassEnclosingInstanceFieldNames.kt"),
        "LocalClassEnclosingInstanceFieldNames",
    );
}
