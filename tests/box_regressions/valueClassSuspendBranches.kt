// A suspend call hands a value class over as its box. A conditional that merges it with a carrier
// unboxes it there, and boxes the joined value for a supertype or a nullable type.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

suspend fun counted(raw: Int): Count = Count(raw)

fun shown(count: Count?): String = count.toString()

suspend fun elvisNullable(count: Count?): String = shown(count ?: counted(7))

suspend fun maybeCounted(raw: Int): Count? = if (raw == 0) null else Count(raw)

suspend fun triedNullable(raw: Int): String {
    val got: Count? = try { maybeCounted(raw) } catch (e: Exception) { Count(1) }
    return "$got"
}

suspend fun branchAny(c: Boolean): String {
    val got: Any = if (c) Count(1) else counted(8)
    return "$got"
}

fun box(): String {
    var got = ""
    val body: suspend () -> Unit = {
        got = "${elvisNullable(null)};${elvisNullable(Count(3))};" +
            "${branchAny(false)};${branchAny(true)};${triedNullable(0)};${triedNullable(4)}"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    val expected = "Count(raw=7);Count(raw=3);Count(raw=8);Count(raw=1);null;Count(raw=4)"
    return if (got == expected) "OK" else got
}
