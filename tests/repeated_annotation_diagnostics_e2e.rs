//! kotlinc's REPEATED_ANNOTATION, at the same places and no others.

use super::common;

#[test]
fn a_non_repeatable_annotation_applied_twice_is_reported_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[
        (
            "AfterFileAnnotation.kt",
            "@file:Once\n\
             @Once class AfterFile\n",
        ),
        (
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
        ),
        ],
        &[],
    );
}

/// A type annotation is checked only within a declared type: at the annotation when it is written
/// on that type, at the start of the whole type when it is written inside it.
#[test]
fn a_repeated_type_annotation_is_reported_only_in_declared_types_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "RepeatedTypeAnnotation.kt",
            "@Target(AnnotationTarget.TYPE) annotation class Ty\n\
             class Box<T>\n\
             open class Sup<T>\n\
             interface I\n\
             class G : ArrayList<@Ty @Ty Int>()\n\
             class Q : @Ty @Ty I\n\
             val f = listOf<@Ty @Ty Int>()\n\
             val k = 1 as @Ty @Ty Int\n\
             fun l(vararg x: @Ty @Ty Int) {}\n\
             fun @Ty @Ty Int.receiver() {}\n\
             fun <T : @Ty @Ty Any> bound(x: T) {}\n\
             fun checked(x: Any) = x is List<@Ty @Ty Any?>\n\
             fun a(x: List<@Ty @Ty Int>) {}\n\
             fun b(x: List<List<@Ty @Ty Int>>) {}\n\
             fun c(x: (@Ty @Ty Int) -> Unit) {}\n\
             fun d(x: () -> @Ty @Ty Int) {}\n\
             val e: List<@Ty @Ty Int>? = null\n\
             fun r(): List<@Ty @Ty Int>? = null\n\
             typealias T = List<@Ty @Ty Int>\n\
             fun h(x: @Ty @Ty Int) {}\n\
             fun i(x: @Ty @Ty List<@Ty @Ty Int>) {}\n\
             fun w(vararg x: List<@Ty @Ty Int>) {}\n\
             fun m(x: Map<String, @Ty @Ty Int>, y: Box<out @Ty @Ty Int>) {}\n\
             class O(val p: List<@Ty @Ty Int>, q: @Ty @Ty Int)\n\
             fun locals() {\n\
             \x20   val v: List<@Ty @Ty Int>? = null\n\
             \x20   for (n: @Ty @Ty Int in listOf(1)) {}\n\
             \x20   listOf(1).forEach { n: @Ty @Ty Int -> }\n\
             \x20   try {} catch (t: @Ty @Ty Exception) {}\n\
             }\n",
        )],
        &[],
    );
}
