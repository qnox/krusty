//! A supertype cycle is `CYCLIC_INHERITANCE_HIERARCHY`: with diagnostic names rendered, krusty prints
//! kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn a_supertype_cycle_is_cyclic_inheritance_hierarchy() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A : B()\nopen class B : A()\n",
    )]);
}
