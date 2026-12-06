class Handle(val failure: Throwable? = null) : AutoCloseable {
    var closed = false
    override fun close() {
        closed = true
        if (failure != null) throw failure
    }
}

fun box(): String {
    var counter = 4
    val plain = Handle()
    val value = plain.use { ++counter }
    if (value != 5 || !plain.closed) return "fail plain"

    val closeFailure = IllegalStateException("close")
    val body = Handle(closeFailure)
    try {
        body.use { throw IllegalArgumentException("body") }
        return "fail no throw"
    } catch (e: IllegalArgumentException) {
        if (e.message != "body") return "fail message: ${e.message}"
        if (e.suppressedExceptions != listOf<Throwable>(closeFailure)) return "fail suppressed: ${e.suppressedExceptions}"
    }
    if (!body.closed) return "fail closed"
    return "OK"
}
