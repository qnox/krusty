//! A private inline function's body is published by each non-private inline function that calls
//! it, so kotlinc rejects the call when the body uses a private class.

use super::common;

#[test]
fn a_private_class_published_through_a_private_inline_function_is_reported_like_kotlinc() {
    let source = r#"package sample.exposure

private class Secret {
    fun answer() = 1
}

private inline fun construct() { Secret() }

private inline fun through() { construct() }

internal inline fun direct() {
    construct()
}

internal inline fun indirect() {
    through()
}

internal inline fun beforeItsCallee() {
    later()
}

private inline fun later() = Secret().answer()

class Holder {
    private class Nested {
        fun read() = "OK"
    }

    private inline fun create() = Nested().read()

    internal inline fun expose() = create()
}

private inline fun tested(value: Any) = value is Secret

internal inline fun typeTest(value: Any) = tested(value)

private inline fun harmless() = 1

internal inline fun allowed() = harmless()

private class Outer {
    class Inner
}

private inline fun nestedInPrivate(value: Any) = value is Outer.Inner

internal inline fun publicNestedInPrivate(value: Any) = nestedInPrivate(value)

private inline fun outer(value: Any) = value is Outer

internal inline fun outerItself(value: Any) = outer(value)

private inline fun privateCaller() {
    construct()
}

internal fun notInline() {
    construct()
    privateCaller()
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
