OPTIONAL_JVM_INLINE_ANNOTATION
value class Outcome<out T>(val value: Any?) {
    val isFailure: Boolean get() = value is Failure

    companion object {
        inline fun <T> success(value: T): Outcome<T> = Outcome(value)
        inline fun <T> failure(exception: Throwable): Outcome<T> = Outcome(Failure(exception))
    }

    class Failure(val exception: Throwable)
}

object Comp {
    inline fun success(x: Any?): Any? = x
}

inline fun <R> runCatchingOutcome(block: () -> R): Outcome<R> = try {
    Outcome.success(block())
} catch (e: Throwable) {
    Outcome.failure(e)
}

inline fun runDirect(block: () -> Any?): Any? = Comp.success(block())

fun foo(): String = "a"
fun bar(): String = "OK"

fun liveZeroLengthLocal(b: Boolean): String {
    if (b) {
        val kept = foo()
    }
    return bar()
}

fun box(): String {
    val r = runCatchingOutcome { TODO() }
    if (!r.isFailure) return "FAIL: expected failure"
    var caught = false
    try {
        runDirect { throw RuntimeException() }
    } catch (e: Throwable) {
        caught = true
    }
    if (!caught) return "FAIL: expected throw"
    if (liveZeroLengthLocal(true) != "OK") return "FAIL: bar"
    return "OK"
}
