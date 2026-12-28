//! kotlinc's REPEATED_ANNOTATION, at the same places and no others.

use super::common;

#[test]
fn a_non_repeatable_annotation_applied_twice_is_reported_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "RepeatedAnnotation.kt",
            "@file:Once @file:Once\n\
             @Target(AnnotationTarget.FILE, AnnotationTarget.CLASS, AnnotationTarget.FUNCTION,\n\
             \x20   AnnotationTarget.PROPERTY, AnnotationTarget.FIELD, AnnotationTarget.VALUE_PARAMETER,\n\
             \x20   AnnotationTarget.PROPERTY_GETTER, AnnotationTarget.TYPE)\n\
             annotation class Once(val x: Int = 0)\n\
             typealias Alias = Once\n\
             @Once(1) @Once(2) class Twice\n\
             @Once public @Once @Alias fun thrice(@Once @Once x: Int, @Once y: Int) = x + y\n\
             class Holder(@param:Once @Once val a: Int, @property:Once @field:Once val b: Int) {\n\
             \x20   @Once @field:Once @property:Once val c: Int = 0\n\
             \x20   @Once @get:Once var d: Int = 0\n\
             \x20   @get:Once @get:Once val e: Int = 0\n\
             }\n\
             val f: @Once @Once Int = 0\n\
             @Retention(AnnotationRetention.SOURCE) @Repeatable annotation class Many\n\
             @Retention(AnnotationRetention.SOURCE)\n\
             @java.lang.annotation.Repeatable(Each.Container::class)\n\
             annotation class Each { annotation class Container(val value: Array<Each>) }\n\
             @Many @Many @Each @Each class Fine\n",
        )],
        &[],
    );
}
