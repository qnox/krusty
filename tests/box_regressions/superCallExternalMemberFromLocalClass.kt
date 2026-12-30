// WITH_STDLIB
// MODULE: lib
// FILE: Base.kt
package dep

open class Base {
    open fun configure(builder: String): String = "base:$builder"
}

// MODULE: main(lib)
// FILE: Sub.kt
import dep.Base

class Sub : Base() {
    fun fromLocal(builder: String): String {
        class Local {
            fun call(): String = super@Sub.configure(builder)
        }
        return Local().call()
    }
}

fun box(): String {
    val g = Sub().fromLocal("loc")
    if (g != "base:loc") return "local: $g"
    return "OK"
}
