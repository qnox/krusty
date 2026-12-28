//! Overriding Java's flexible `T!` at a type parameter, and testing against an erased type inside
//! an inline function.

use super::common;

/// `T!` bound to the overriding class's own `E` is still flexible: `E & Any` overrides it as a
/// value or an invariant argument, but not inside a projection.
#[test]
fn a_definitely_non_null_override_of_a_flexible_input_matches_kotlinc() {
    let sources = [
        (
            "Foo.java",
            r#"public interface Foo<T> {
    void value(T t);
    void invariant(Box<T> box);
    void projected(Box<? extends T> box);
}
"#,
        ),
        (
            "Main.kt",
            r#"class Box<T>

class Accepted<E> : Foo<E> {
    override fun value(t: E & Any) {}
    override fun invariant(box: Box<E & Any>) {}
    override fun projected(box: Box<out E>) {}
}

abstract class Rejected<E> : Foo<E> {
    override fun projected(box: Box<out E & Any>) {}
}
"#,
        ),
    ];
    // The listed potential signature spells the Java parameter differently, so only the errors'
    // positions and first lines are compared.
    let result = common::compiler_diagnostics(&sources, &[]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let rendered = |output: &str| {
        common::compiler_errors(output)
            .iter()
            .map(|error| {
                format!(
                    "{}:{}:{}: {}",
                    error.file, error.line, error.column, error.message
                )
            })
            .collect::<Vec<_>>()
    };
    let kotlinc_errors = rendered(&result.reference_stderr);
    assert_eq!(
        kotlinc_errors,
        ["Main.kt:10:5: 'projected' overrides nothing. Potential signatures for overriding:"]
    );
    assert_eq!(rendered(&krusty_output), kotlinc_errors, "{krusty_output}");
}

#[test]
fn an_erased_type_test_in_an_inline_function_is_reported() {
    let sources = [(
        "Erased.kt",
        r#"inline fun list(v: Any?): Boolean = v is List<String>

inline fun <reified T> face(v: Any?): Boolean = v is (T & Any)
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args).len(),
        2
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}
