//! Two declarations that share a JVM signature are `CONFLICTING_JVM_DECLARATIONS`: with diagnostic
//! names rendered, krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn top_level_functions_with_one_jvm_signature_conflict() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "fun f(list: List<String>) {}\nfun f(list: List<Int>) {}\n",
    )]);
}
