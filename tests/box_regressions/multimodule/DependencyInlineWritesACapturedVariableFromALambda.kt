// MODULE: lib
// FILE: Library.kt
package fixtures

fun later(block: () -> Unit) {
    block()
}

class Channel {
    private fun held() {}
    fun run() {
        held()
    }
}

// A variable a lambda writes is shared through a box, whose setter the expansion calls.
inline fun <reified T> countOnce(value: Any): Int {
    var n = 0
    later { if (value is T) n = 1 }
    return n
}

inline fun countPlain(value: Any): Int {
    var n = 0
    later { if (value is String) n = 1 }
    return n
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (countOnce<String>("a") != 1) return "Fail reified match"
    if (countOnce<Int>("a") != 0) return "Fail reified mismatch"
    if (countPlain("a") != 1) return "Fail plain"
    Channel().run()
    return "OK"
}
