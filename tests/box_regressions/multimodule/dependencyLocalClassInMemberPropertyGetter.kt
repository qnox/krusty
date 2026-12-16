// MODULE: lib
// FILE: Holder.kt
package lib

open class Base(val label: String)

class Holder {
    val instance: String
        get() {
            val local = object : Base("OK") {
                fun read(): String = label
            }
            return local.read()
        }
}

// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String = Holder().instance
