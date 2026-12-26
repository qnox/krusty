// MODULE: lib
// FILE: Library.kt
package fixtures

var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Bounded(val raw: Int) {
    init {
        log += "b$raw;"
        if (isNegative()) throw IllegalStateException("negative $raw")
    }

    fun isNegative() = raw < 0
}

fun made(raw: Int): Bounded = Bounded(raw).apply { log += "made$raw;" }

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    log = ""
    val three = Bounded(1).raw + Bounded(2).raw
    if (three != 3 || log != "b1;b2;") return "init: $three $log"
    log = ""
    try {
        Bounded(-4)
        return "no exception"
    } catch (e: IllegalStateException) {
        if (e.message != "negative -4" || log != "b-4;") return "thrown: ${e.message} $log"
    }
    log = ""
    if (made(5).raw != 5 || log != "b5;made5;") return "apply: $log"
    return "OK"
}
