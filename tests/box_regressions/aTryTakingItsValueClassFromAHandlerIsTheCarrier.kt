OPTIONAL_JVM_INLINE_ANNOTATION value class Outcome<out T>(val value: Any?) {
    companion object {
        inline fun <T> failure(cause: Throwable): Outcome<T> = Outcome(Failure(cause))
    }
}
class Failure(val cause: Throwable)
fun fail(): Nothing = throw IllegalStateException()
inline fun <R> attempt(block: () -> R): Outcome<R> =
    try { Outcome(block()) } catch (e: Throwable) { Outcome.failure(e) }
fun failed(): Boolean = attempt { fail() }.value is Failure
fun box(): String = if (failed()) "OK" else "fail"
