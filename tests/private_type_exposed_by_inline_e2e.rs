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

/// What kotlinc's inlined body no longer refers to: folded constants, type arguments, and calls or
/// uses that live in a lambda's or an object's own class.
#[test]
fn a_use_that_does_not_reach_the_published_body_is_accepted_like_kotlinc() {
    let source = r#"private class P {
    fun m() = 1
}

private object O {
    const val K = 4
}

private enum class E { A }

private inline fun constant() = O.K
internal inline fun usesConstant() = constant()

private inline fun entryName() = E.A.name
internal inline fun usesEntryName() = entryName()

private inline fun typeArgument() {
    val q: List<P>? = null
}
internal inline fun usesTypeArgument() = typeArgument()

private inline fun detached() {
    val block = { P() }
}
internal inline fun usesDetached() = detached()

private inline fun construct() {
    P()
}
internal inline fun fromInlineLambda() = listOf(1).map { construct() }
internal inline fun fromLocalLambda() {
    val block = { construct() }
    block()
}
internal inline fun fromRun() {
    run { construct() }
}
internal inline fun fromDefault(block: () -> Unit = { construct() }) = block()

private inline val suppressedProperty: Int
    get() = P().m()

@Suppress("PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_ERROR")
internal inline fun suppressedFunctionCall() {
    construct()
}

@Suppress("PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_ERROR")
internal inline fun suppressedPropertyRead() = suppressedProperty
"#;
    common::assert_accepted_like_kotlinc(source);
}

/// Private inline accessors are followed like functions, and a companion is reached through its
/// class.
#[test]
fn accessors_and_companions_of_a_private_class_are_reported_like_kotlinc() {
    let source = r#"private class P {
    fun m() = 1

    companion object {
        val c = 2
    }
}

private inline val property: Int
    get() = P().m()

internal inline fun readsProperty() = property

private inline val inner: Int
    get() = P().m()

private inline fun readsInner() = inner

internal inline fun throughAccessor() = readsInner()

private var stored = 0

private inline var written: Int
    get() = stored
    set(value) {
        stored = value + P().m()
    }

internal inline fun writes() {
    written = 1
}

private inline fun companionRead() = P.c

internal inline fun usesCompanion() = companionRead()

private inline fun inlinedLambda() {
    run { P() }
}

internal inline fun usesInlinedLambda() = inlinedLambda()

private enum class PrivateEnum { A }

private inline fun enumEntriesSize() = PrivateEnum.entries.size

internal inline fun usesEnumEntriesSize() = enumEntriesSize()
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
