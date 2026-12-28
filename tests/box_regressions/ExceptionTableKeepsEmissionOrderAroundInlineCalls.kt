// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the exception table order is JVM bytecode.

var log = ""

fun note(s: String) {
    log += s
}

fun normalized(s: String): String? = s.ifEmpty { null }

fun finishesWithANothingCall(x: String): String {
    try {
        val value = x.let { error("never $it") }
        return value
    } finally {
        runCatching { note("f") }
            .onFailure { ex -> note("failed ${ex.message}") }
    }
}

fun returnsAfterAnInlineCall(x: String): String {
    try {
        val value = x.let { normalized(it) ?: "none" }
        return value
    } finally {
        runCatching { note("g") }
            .onFailure { ex -> note("failed ${ex.message}") }
    }
}

fun box(): String {
    try {
        finishesWithANothingCall("a")
        return "no error"
    } catch (_: IllegalStateException) {
    }
    if (returnsAfterAnInlineCall("") != "none") return "none"
    if (returnsAfterAnInlineCall("b") != "b") return "value"
    return if (log == "fgg") "OK" else "fail $log"
}
