// Library exception constructors preserve their messages, causes and class identity.
fun fail(reason: Any?): Nothing = throw AssertionError(reason)

private class RenderedFailure : Exception() {
    override fun toString(): String = "rendered"
}

fun box(): String {
    val message = try {
        fail("rejected")
    } catch (e: AssertionError) {
        e.message
    }
    if (message != "rejected") return "Fail: $message"
    val failure = RenderedFailure()
    try {
        fail(failure)
    } catch (e: AssertionError) {
        if (e.message != "rendered") return "Fail rendering: ${e.message}"
        if (e.cause !== failure) return "Fail cause identity"
    }
    val caught = try {
        throw Error("plain", IllegalStateException("cause"))
    } catch (e: Error) {
        e.cause?.message
    }
    if (caught != "cause") return "Fail cause: $caught"
    return "OK"
}
