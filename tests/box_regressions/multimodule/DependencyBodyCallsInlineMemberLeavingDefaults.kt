// A dependency body that calls an inline member of an open class of its library, leaving
// arguments to the member's defaults (as `JobSupport.cancel` calls its inline
// `defaultCancellationException()`), expands the member in place with its defaults on every lane:
// on Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
open class Job {
    @Suppress("NOTHING_TO_INLINE")
    inline fun describe(message: String? = null, cause: Throwable? = null, tag: Int = 7): String =
        "${message ?: "none"}/${cause?.message ?: "none"}/$tag"

    fun cancel(): String = describe()

    fun cancelWithMessage(message: String): String = describe(message)
}

// MODULE: main(lib)
fun box(): String {
    val job = Job()
    if (job.cancel() != "none/none/7") return "FAIL plain: ${job.cancel()}"
    if (job.cancelWithMessage("m") != "m/none/7") return "FAIL message: ${job.cancelWithMessage("m")}"
    return "OK"
}
