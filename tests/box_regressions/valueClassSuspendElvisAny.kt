// A suspend call's value class, taken as the fallback of an elvis into a supertype, prints as its box.
import kotlin.coroutines.*
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)
suspend fun counted(raw: Int): Count = Count(raw)
suspend fun elvisAny(count: Count?): String {
    val got: Any = count ?: counted(6)
    return "$got"
}
fun box(): String {
    var got = ""
    val body: suspend () -> Unit = { got = "${elvisAny(null)};${elvisAny(Count(2))}" }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (got == "Count(raw=6);Count(raw=2)") "OK" else got
}
