// A library function passes a reference to a suspend function where a suspend function value is
// expected, as ktor's `ByteWriteChannel.close` does with `::flushAndClose`. The reference is a
// `KSuspendFunction0`, bound to the receiver for a member and unbound for a top-level function.
// MODULE: lib
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface Channel {
    suspend fun flushAndClose()
    fun cancel(cause: Throwable?)
}

class Impl(val log: StringBuilder) : Channel {
    override suspend fun flushAndClose() { log.append("flushed;") }
    override fun cancel(cause: Throwable?) { log.append("cancel:${cause?.message};") }
}

internal fun (suspend () -> Unit).fireAndForget() {
    startCoroutine(Continuation(EmptyCoroutineContext) { })
}

fun Channel.close(cause: Throwable?) {
    if (cause == null) {
        ::flushAndClose.fireAndForget()
    } else {
        cancel(cause)
    }
}

val trace = StringBuilder()

suspend fun ping() { trace.append("ping;") }

fun runPing() {
    ::ping.fireAndForget()
}

// MODULE: main(lib)
fun box(): String {
    val log = StringBuilder()
    val channel = Impl(log)
    channel.close(null)
    channel.close(RuntimeException("x"))
    if (log.toString() != "flushed;cancel:x;") return "fail: channel $log"
    runPing()
    if (trace.toString() != "ping;") return "fail: ping $trace"
    return "OK"
}
