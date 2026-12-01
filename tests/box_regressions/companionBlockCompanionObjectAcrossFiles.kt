// LANGUAGE: +CompanionBlocks
// FILE: Main.kt
fun box(): String {
    // The log's own file is initialized before any class touches it, so the order below is the
    // class's alone.
    log += ""
    // The first use of the class is a read of a block property declared in another file. It
    // initializes the class's static state and its companion object, once, before the read returns.
    if (Owner.value != 1) return "Fail: value ${Owner.value}"
    if (log != "VO") return "Fail: $log"
    if (Owner.value != 1 || log != "VO") return "Fail: initialized twice: $log"
    return "OK"
}

// FILE: Classes.kt
var log = ""

fun note(step: String): Int {
    log += step
    return log.length - step.length + 1
}

class Owner {
    companion { val value = note("V") }
    companion object {
        init { note("O") }
    }
}
