//! An annotation on a declaration outside its targets is `WRONG_ANNOTATION_TARGET`, or
//! `WRONG_ANNOTATION_TARGET_WITH_USE_SITE_TARGET` under a use-site target: with diagnostic names
//! rendered, krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn an_annotation_on_a_declaration_outside_its_targets_is_wrong_annotation_target() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "@Target(AnnotationTarget.FUNCTION) annotation class F\n\
         @Target(AnnotationTarget.PROPERTY) annotation class P\n\
         @F class C(@F val x: Int) {\n    @F val y: Int = 1\n    @field:F val z: Int = 2\n    \
         @get:P val w: Int = 3\n}\n",
    )]);
}
