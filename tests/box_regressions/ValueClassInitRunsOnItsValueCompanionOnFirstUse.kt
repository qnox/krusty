// TARGET_BACKEND: JVM_IR, NATIVE
// WITH_STDLIB
// PLATFORM-SPECIFIC: kotlinc-wasm initializes a companion when the file starts, not at the first use
// of its class, so the order is checked on the JVM and Native only. The shared
// ValueClassInitRunsOnItsValue.kt pins the number of runs on every target.
// A value class with a secondary constructor and a companion whose `init` logs: the construction
// that runs on the value still starts the companion, once, at the first use.
var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tagged(val raw: Int) {
    constructor(text: String) : this(text.length)

    companion object {
        init {
            log += "companion;"
        }
    }
}

fun box(): String {
    log = ""
    if (Tagged(6).raw != 6 || Tagged(7).raw != 7 || log != "companion;") return "companion: $log"
    return "OK"
}
