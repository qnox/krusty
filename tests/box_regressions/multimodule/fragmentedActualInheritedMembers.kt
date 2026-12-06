// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package actualinherited

expect class A() {
    fun foo(s: String): String

    val bar: String
}

fun commonValue(s: String): String {
    val a = A()
    return a.foo(s) + a.bar
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package actualinherited

open class B {
    fun foo(s: String) = s

    val bar: String = "K"
}

actual class A : B()

fun box(): String = commonValue("O")
