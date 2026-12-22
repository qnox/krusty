//! A modifier its containing declaration rejects is `WRONG_MODIFIER_CONTAINING_DECLARATION`: with
//! diagnostic names rendered, krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn a_modifier_in_a_container_that_rejects_it_is_wrong_modifier_containing_declaration() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface J { protected fun h() }\n",
    )]);
}

#[test]
fn a_modifier_on_a_top_level_classifier_that_rejects_the_file_is_wrong_modifier_containing_declaration(
) {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "protected enum class E\nprotected object O\nprotected class C\n",
    )]);
}
