// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmStatic` exists only on the JVM (kotlinc rejects it outside common sources
// on Native and Wasm), where kotlinc calls a protected `@JvmStatic` companion member through the
// outer class's static proxy.
// A subclass in another module and package uses its compiled superclass companion's protected
// members unqualified. A protected `@JvmStatic` function, getter or setter is reached
// through the outer class's static proxy, since the companion's own method is not accessible from
// that package.
// MODULE: lib
// FILE: base.kt
package base

open class Base {
    companion object {
        @JvmStatic protected fun first(): String = "O"
        @JvmStatic protected val second: String = "K"
        @JvmStatic protected var third: String = "?"
        protected const val FOURTH = "!"
    }
}

// MODULE: box(lib)
// FILE: box.kt
import base.Base

class Sub : Base() {
    fun result(): String {
        third = "x"
        return first() + second + third + FOURTH
    }
}

fun box(): String = if (Sub().result() == "OKx!") "OK" else "fail"
