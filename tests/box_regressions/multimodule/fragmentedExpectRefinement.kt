// LANGUAGE: +MultiPlatformProjects +ExpectRefinement
// WITH_STDLIB
// MODULE: common
// FILE: Common.kt
package refinement

expect class Foo {
    fun foo(): String
}

fun common(foo: Foo): String {
    return foo.foo()
}

// MODULE: intermediate()()(common)
// FILE: Intermediate.kt
package refinement

@OptIn(kotlin.ExperimentalMultiplatform::class)
@kotlin.experimental.ExpectRefinement
expect class Foo {
    fun foo(): String
    fun bar(): String
}

fun intermediate(foo: Foo): String {
    return foo.bar()
}

// MODULE: platform()()(intermediate)
// FILE: Platform.kt
package refinement

actual class Foo {
    actual fun foo(): String = "O"
    actual fun bar(): String = "K"
}

fun box(): String = common(Foo()) + intermediate(Foo())
