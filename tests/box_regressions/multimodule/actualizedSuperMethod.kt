// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package supers

expect open class Parent() {
    open fun call(value: String): String
}

class Child : Parent() {
    override fun call(value: String): String = super.call(value) + "K"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package supers

actual open class Parent actual constructor() {
    actual open fun call(value: String): String = value
}

fun box(): String = Child().call("O")
