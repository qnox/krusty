//! A possibly-null argument is no evidence for the `T` of a `T & Any` parameter.

use super::common;

#[test]
fn a_type_parameter_with_only_rejected_evidence_is_reported_uninferred() {
    let sources = [(
        "Uninferred.kt",
        r#"class Foo<T, U>
class Box<T>
fun <T> one(x: T & Any) {}
fun <T, U> two(x: Foo<T & Any, U>) {}
fun <T> box(x: Box<T & Any>) {}
fun <T> both(y: T, x: T & Any) {}
fun <T> ret(x: T & Any): T = x
fun <T, U> mixed(x: T & Any, u: U) {}

fun <V> u1(v: V, s: String?, b: Box<String?>, f: Foo<String?, Int>) {
    one(v)
    one(s)
    box(b)
    two(f)
    both(v, v)
    both(s, s)
    ret(v)
    mixed(v, 1)
    one<String>(s)
}
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
        "Uninferred.kt:11:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:11:9: argument type mismatch: actual type is 'V (of fun <V> u1)', but 'uninferred T (of fun <T> one) & Any' was expected.",
        "Uninferred.kt:12:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:12:9: argument type mismatch: actual type is 'String?', but 'uninferred T (of fun <T> one) & Any' was expected.",
        "Uninferred.kt:13:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:13:9: argument type mismatch: actual type is 'Box<String?>', but 'Box<uninferred T (of fun <T> box) & Any>' was expected.",
        "Uninferred.kt:14:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:14:5: cannot infer type for type parameter 'U'. Specify it explicitly.",
        "Uninferred.kt:14:9: argument type mismatch: actual type is 'Foo<String?, Int>', but 'Foo<uninferred T (of fun <T, U> two) & Any, uninferred U (of fun <T, U> two)>' was expected.",
        "Uninferred.kt:15:13: argument type mismatch: actual type is 'V (of fun <V> u1)', but 'V (of fun <V> u1) & Any' was expected.",
        "Uninferred.kt:16:13: argument type mismatch: actual type is 'String?', but 'String' was expected.",
        "Uninferred.kt:17:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:17:9: argument type mismatch: actual type is 'V (of fun <V> u1)', but 'uninferred T (of fun <T> ret) & Any' was expected.",
        "Uninferred.kt:18:5: cannot infer type for type parameter 'T'. Specify it explicitly.",
        "Uninferred.kt:18:11: argument type mismatch: actual type is 'V (of fun <V> u1)', but 'uninferred T (of fun <T, U> mixed) & Any' was expected.",
        "Uninferred.kt:19:17: argument type mismatch: actual type is 'String?', but 'String' was expected.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

#[test]
fn an_expected_type_is_evidence_for_the_type_parameter() {
    let sources = [(
        "Expected.kt",
        r#"class W<T>(x: T & Any)
fun <T> one(x: T & Any): T = x
fun <T> cb(x: T & Any, f: (T) -> Unit) {}
fun <T> list(x: T & Any): List<T> = listOf()

fun a(s: String?) {
    val r: String = one(s)
    val q: String? = one(s)
    val w: W<String> = W(s)
    cb(s) { x: String -> }
    val l: List<String> = list(s)
    val y: Any = one(s)
    val m: Int = one(s)
}
fun c(s: String?): String = one(s)
fun d(s: String?): String {
    return one(s)
}
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}
