//! A fun interface that replaces an inherited abstract method with a default keeps the remaining
//! abstract method as its single abstract method. An untyped constructor lambda is that method's
//! function. A written parameter that does not fit is one parameter-type mismatch.

use std::path::PathBuf;

use super::common;
use super::diagnostics_parity_support::errors;

const KOTLIN: &str = "\
fun interface Base<T> {\n\
    fun accept(value: T)\n\
}\n\
\n\
fun interface Sub<T> : Base<T> {\n\
    fun consume(value: T)\n\
    override fun accept(value: T) = consume(value)\n\
}\n\
\n\
fun take(consumer: Sub<String>) {\n\
    consumer.accept(\"ok\")\n\
}\n\
\n\
fun accepted() {\n\
    val omitted = Sub<String> { }\n\
    val named = Sub<String> { value -> }\n\
    val typed = Sub<String> { value: String -> }\n\
    val implicit = Sub<String> { it }\n\
    take { }\n\
    take { value -> }\n\
    take { it }\n\
}\n\
\n\
fun expected(): Sub<String> = Sub { value: String -> }\n\
\n\
fun rejected() {\n\
    val wrong = Sub<String> { value: Int -> }\n\
}\n\
";

const JAVA_FACE: &str = "\
@FunctionalInterface\n\
public interface JConsumer<T> extends java.util.function.Consumer<T> {\n\
    void consume(T t);\n\
\n\
    @Override\n\
    default void accept(T t) {\n\
        consume(t);\n\
    }\n\
}\n\
";

const JAVA_USE: &str = "\
fun take(consumer: JConsumer<String>) {\n\
    consumer.accept(\"ok\")\n\
}\n\
\n\
fun accepted() {\n\
    val omitted = JConsumer<String> { }\n\
    val named = JConsumer<String> { value -> }\n\
    val typed = JConsumer<String> { value: String -> }\n\
    val implicit = JConsumer<String> { it }\n\
    take { }\n\
    take { value -> }\n\
    take { it }\n\
}\n\
\n\
fun rejected() {\n\
    val wrong = JConsumer<String> { value: Int -> }\n\
}\n\
";

fn observed(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
) -> Vec<(String, usize, usize, String)> {
    let result = common::compiler_diagnostics(sources, classpath);
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    let krusty = krusty
        .into_iter()
        .map(|error| (error.file, error.line, error.column, error.message))
        .collect::<Vec<_>>();
    let reference = reference
        .into_iter()
        .map(|error| (error.file, error.line, error.column, error.message))
        .collect::<Vec<_>>();
    assert_eq!(
        krusty.len(),
        reference.len(),
        "diagnostic count\nkrusty: {krusty:?}\nkotlinc: {reference:?}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(
        krusty, reference,
        "krusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
    krusty
}

#[test]
fn kotlin_default_override_keeps_the_remaining_abstract_method() {
    let found = observed(&[("DefaultOverride.kt", KOTLIN)], &[]);
    assert_eq!(found.len(), 1, "one diagnostic, got {found:?}");
    assert_eq!(
        found,
        [(
            "DefaultOverride.kt".to_string(),
            27,
            27,
            "parameter type mismatch: actual type is 'Int', but 'String' was expected.".to_string()
        )]
    );
}

#[test]
fn java_default_override_keeps_the_remaining_abstract_method() {
    let classes = common::javac_compile(
        &[("JConsumer.java".to_string(), JAVA_FACE.to_string())],
        &[],
    )
    .expect("javac compiles the functional interface")
    .0;
    let found = observed(&[("JavaDefaultOverride.kt", JAVA_USE)], &[classes]);
    assert_eq!(found.len(), 1, "one diagnostic, got {found:?}");
    assert_eq!(
        found,
        [(
            "JavaDefaultOverride.kt".to_string(),
            16,
            33,
            "parameter type mismatch: actual type is 'Int', but 'String!' was expected."
                .to_string()
        )]
    );
}

/// The unshaped-lambda diagnostic drop keys on byte offsets in a sink shared by every
/// file. A valid constructor lambda in a later file must leave an earlier file's error
/// in place when those offsets overlap.
#[test]
fn a_later_sam_constructor_keeps_an_earlier_files_error() {
    const EARLIER: &str = "\
fun z()=1\n\
fun broken(): Int = \"no\"\n\
\n\
fun interface Base<T> {\n\
    fun accept(value: T)\n\
}\n\
\n\
fun interface Sub<T> : Base<T> {\n\
    fun consume(value: T)\n\
    override fun accept(value: T) = consume(value)\n\
}\n\
";
    const LATER: &str = "fun accepted() = Sub<String> { value -> value }\n";
    let found = observed(&[("Earlier.kt", EARLIER), ("Later.kt", LATER)], &[]);
    assert_eq!(found.len(), 1, "one diagnostic, got {found:?}");
    assert_eq!(
        found,
        [(
            "Earlier.kt".to_string(),
            2,
            21,
            "return type mismatch: expected 'Int', actual 'String'.".to_string()
        )]
    );
}

#[test]
fn default_override_sam_constructor_runs() {
    let source = include_str!("box_regressions/samDefaultOverride.kt");
    common::expect_box_same_as_kotlinc(source, "samDefaultOverride");
}
