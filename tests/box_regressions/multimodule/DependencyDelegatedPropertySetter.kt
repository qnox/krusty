// MODULE: lib
// FILE: Library.kt
package fixtures

interface Fields {
    var day: Int
}

class Plain : Fields {
    override var day: Int = 1
}

class Holder(private val inner: Fields) : Fields by inner

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    val plain = Plain()
    val holder = Holder(plain)
    holder.day = 7
    if (plain.day != 7) return "Fail write: ${plain.day}"
    if (holder.day != 7) return "Fail read: ${holder.day}"
    return "OK"
}
