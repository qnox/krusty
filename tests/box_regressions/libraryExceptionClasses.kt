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
    val nullMessage = AssertionError(null as Any?)
    // The JVM type is Java's AssertionError. The KLIB runtimes own Kotlin's declaration.
    val expectedNullMessage = if (AssertionError().toString() == "java.lang.AssertionError") "null" else null
    if (nullMessage.message != expectedNullMessage) return "Fail null message: ${nullMessage.message}"
    if (nullMessage.cause != null) return "Fail null message cause: ${nullMessage.cause}"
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
