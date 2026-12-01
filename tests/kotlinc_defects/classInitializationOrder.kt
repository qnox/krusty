// LANGUAGE: +CompanionBlocksAndExtensions
var log = ""

fun note(step: String): String {
    log += step
    return step
}

open class Base {
    companion {
        val base = note("B")
    }
}

class Derived(val argument: String) : Base() {
    companion {
        val derived = note("D")
    }
}

fun box(): String {
    Derived(note("a"))
    return log
}
