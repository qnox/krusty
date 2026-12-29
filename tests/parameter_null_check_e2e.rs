//! kotlinc guards a parameter whose type cannot be `null`: a sealed class's constructor when it
//! takes a value class, and a type parameter bounded by `T & Any`, on a class as on a function. A data class reads a
//! `T & Any` property without a null test.

use super::common;

use super::common::{compare_with_kotlinc_plugin, method_instructions};

const SOURCE: &str = r#"
@JvmInline value class S(val string: String)
sealed class Secondary { constructor(x: S) }
sealed class Prim(x: S, y: String)
sealed class Plain(val s: String)
class Bounds<T, V : T & Any>(val x: V) {
    fun member(a: V, b: T & Any) {}
}
data class Held<T, U : T & Any>(val x: U, val y: T & Any)
fun <T, V : T & Any> topLevel(a: V, b: T & Any, c: T) {}
"#;

#[test]
fn parameters_that_cannot_be_null_are_guarded_like_kotlinc() {
    for class in ["Plain", "Bounds", "Held", "ParameterNullCheckKt"] {
        common::byte_diff_against_kotlinc_cp(
            "ParameterNullCheck",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

/// A sealed class that takes a value class keeps its guards on the private constructor behind the
/// marker overload.
#[test]
fn sealed_value_class_constructors_are_guarded_like_kotlinc() {
    for (class, constructor) in [
        ("Secondary", "private Secondary(java.lang.String);"),
        ("Prim", "private Prim(java.lang.String, java.lang.String);"),
    ] {
        let built = compare_with_kotlinc_plugin(
            "ParameterNullCheck",
            SOURCE,
            class,
            &[common::stdlib_jar()],
            "25",
            &[],
        )
        .expect("reference kotlinc is provisioned");
        let reference = method_instructions(&built.reference, constructor);
        assert!(!reference.is_empty(), "{class}: constructor not found");
        assert_eq!(
            method_instructions(&built.krusty, constructor),
            reference,
            "{class}"
        );
    }
}
