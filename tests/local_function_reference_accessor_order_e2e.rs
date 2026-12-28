//! A reference written inside a lifted local function calls its target through an `access$`
//! bridge, which kotlinc adds when it reaches the lifted method, after the members' own bridges.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/localFunctionReferenceAccessorOrder.kt");

#[test]
fn accessors_for_references_in_local_functions_are_ordered_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "localFunctionReferenceAccessorOrder",
        PROGRAM,
        &["LocalFunctionReferenceAccessorOrderKt", "H"],
    );
}
