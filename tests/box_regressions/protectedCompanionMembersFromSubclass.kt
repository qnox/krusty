// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmStatic` exists only on the JVM (kotlinc rejects it outside common sources
// on Native and Wasm), where kotlinc calls a protected `@JvmStatic` companion member through the
// outer class's static proxy.
// A subclass in another package uses its superclass companion's protected members unqualified. A
// protected `@JvmStatic` member is reached through the outer class's static proxy, since the
// companion's own method is not accessible from that package.
// FILE: base.kt
package base

open class Base {
    companion object {
        @JvmStatic protected fun first(): String = "O"
        @JvmStatic protected val second: String = "K"
        protected const val THIRD = "!"
    }
}

// FILE: main.kt
import base.Base

class Sub : Base() {
    fun result(): String = first() + second + THIRD
}

fun box(): String = if (Sub().result() == "OK!") "OK" else "fail"
