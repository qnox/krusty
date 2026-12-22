//! An override whose result is not a subtype of the overridden member's is
//! `RETURN_TYPE_MISMATCH_ON_OVERRIDE`: with diagnostic names rendered, krusty prints kotlinc's
//! complete errors, name, message and position.

use super::common;

#[test]
fn an_override_with_an_unrelated_result_is_return_type_mismatch_on_override() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface I { fun f(): Int }\nclass C : I { override fun f(): String = \"\" }\n",
    )]);
}
