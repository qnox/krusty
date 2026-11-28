// A subclass in another package uses its superclass companion's protected members unqualified,
// through the static forms every platform compiles. On the JVM a protected `@JvmStatic` member is
// reached through the outer class's static proxy, since the companion's own method is not
// accessible from that package. Only the JVM imports `kotlin.jvm` by default.
// FILE: base.kt
package base

import kotlin.jvm.JvmStatic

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
