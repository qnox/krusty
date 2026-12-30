//! A parameter typed by a type parameter whose bound is a value class is represented as that value
//! class, so kotlinc guards it only when the value class's carrier excludes `null`.

use super::common;

const SOURCE: &str = r#"
@JvmInline value class NullableCarrier(val x: Any?)
@JvmInline value class TextCarrier(val s: String)

class Box<T> {
    fun go(f: (T) -> Int): Int = 1
}

fun <T : NullableCarrier> nullableBound(t: T): Int = 1
fun <T : TextCarrier> textBound(t: T): Int = 1
fun <T : NullableCarrier, U : T> chained(u: U): Int = 1
fun <T : Result<*>> lambdaBound(a: Box<T>): Int = a.go { 2 }

class Holder<T : NullableCarrier>(val held: T) {
    fun take(x: T): Int = 1
}

class TextHolder<T : TextCarrier>(val held: T) {
    fun take(x: T): Int = 1
}
"#;

#[test]
fn value_class_bounded_parameters_are_guarded_like_kotlinc() {
    for class in ["ValueClassBoundGuardKt", "Holder", "TextHolder"] {
        common::byte_diff_against_kotlinc_cp(
            "ValueClassBoundGuard",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
