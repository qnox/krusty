// WITH_STDLIB
// MODULE: lib
// FILE: Base.kt
package dep

open class Base {
    open fun combine(first: Int, second: String): String = "$first:$second"
    protected open fun hidden(value: Int): Int = value + 1
}

// MODULE: main(lib)
// FILE: Sub.kt
import dep.Base

class Sub : Base() {
    inner class Inner {
        fun call(a: Int, b: String): String = super@Sub.combine(a, b) + ":" + super@Sub.hidden(a)
    }
}

fun box(): String {
    val c = Sub().Inner().call(41, "k")
    return if (c == "41:k:42") "OK" else "inner: $c"
}
