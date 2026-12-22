//! Annotations on the members of a local class and of an anonymous object. Those classifiers are
//! checked with the body that declares them, so their declaration metadata comes from that body's
//! checked result; a separate bodyless pass would see no checked application at all.
use super::common;
use super::diagnostics_parity_support::errors;

const SOURCE: &str = "abstract class Source { abstract fun get(): String }\n\
fun anonymous(): String {\n\
    val source = object : Source() {\n\
        @Deprecated(\"anonymous\")\n\
        override fun get(): String = \"O\"\n\
    }\n\
    val kept = source.javaClass.getMethod(\"get\").isAnnotationPresent(Deprecated::class.java)\n\
    return if (kept) source.get() else \"lost\"\n\
}\n\
fun local(): String {\n\
    class Local {\n\
        @Suppress(\"UNUSED\")\n\
        val value: String = \"K\"\n\
        @Deprecated(\"member\")\n\
        fun get(): String = value\n\
    }\n\
    val kept = Local::class.java.getMethod(\"get\").isAnnotationPresent(Deprecated::class.java)\n\
    return if (kept) Local().get() else \"lost\"\n\
}\n\
fun box(): String = anonymous() + local()\n";

#[test]
fn local_and_anonymous_class_members_keep_their_annotations() {
    common::expect_box_same_as_kotlinc(SOURCE, "LocalClassMemberAnnotations");
}

#[test]
fn invalid_annotations_on_inline_local_classifier_match_kotlinc_without_duplicates() {
    let source = "@Target(AnnotationTarget.PROPERTY)\n\
                  annotation class PropOnly(val name: String)\n\
                  annotation class IntTag(val count: Int)\n\
                  class Host {\n\
                      companion object {\n\
                          const val LABEL = \"host\"\n\
                      }\n\
                      fun other(): Int = 1\n\
                      inline fun make(): Any {\n\
                          return object {\n\
                              @PropOnly(LABEL)\n\
                              @IntTag(\"bad\")\n\
                              fun run(): Int = 1\n\
                          }\n\
                      }\n\
                  }\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("InlineLocalInvalidAnnotations.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        vec![
            "this annotation is not applicable to target 'member function'. Applicable targets: property",
            "argument type mismatch: actual type is 'String', but 'Int' was expected.",
        ],
    );
}
