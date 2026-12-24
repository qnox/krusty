// WITH_STDLIB

// Reading the stack trace of a thrown exception reaches the standard library's own bodies, which
// call members the library's metadata does not publish (on Native, the private `external`
// `NativePtrArray.getArrayLength` behind `Throwable.getStackTrace`).
fun fail(message: String): Nothing = throw IllegalStateException(message)

fun box(): String {
    val trace = try {
        fail("boom")
    } catch (e: IllegalStateException) {
        e.stackTraceToString()
    }
    if (!trace.contains("boom")) return "FAIL: the trace does not name the message: $trace"
    return "OK"
}
