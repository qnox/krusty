// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmStatic` exists only on the JVM (kotlinc rejects it outside common sources
// on Native and Wasm), where kotlinc calls a protected `@JvmStatic` companion member through the
// outer class's static proxy.
// A protected `@JvmStatic` companion function is called with an omitted argument and through a
// receiver that runs code, from its outer class, from a subclass in the same module, and from a
// subclass in another module and package. A call that omits an argument goes through
// the companion's own `$default` stub, while the other calls go through the outer class's static
// proxy; the receiver that runs code is evaluated on every path.
// MODULE: lib
// FILE: base.kt
package base

var log = ""

open class Base {
    companion object {
        @JvmStatic protected fun f(x: Int = 1): String = "f$x"
    }

    fun receiver(): Companion {
        log += "r"
        return Companion
    }

    fun inside(): String = f() + receiver().f(2) + receiver().f()
}

// FILE: local.kt
package base

class Near : Base() {
    fun near(): String = f() + receiver().f(3)
}

// MODULE: box(lib)
// FILE: box.kt
import base.Base
import base.Near
import base.log

class Far : Base() {
    fun far(): String = f() + f(4) + receiver().f(5) + receiver().f()
}

fun box(): String {
    val result = Far().inside() + Near().near() + Far().far()
    if (result != "f1f2f1f1f3f1f4f5f1") return "fail: $result"
    if (log != "rrrrr") return "fail: $log"
    return "OK"
}
