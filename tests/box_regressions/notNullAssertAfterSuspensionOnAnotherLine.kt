// WITH_STDLIB
import kotlin.coroutines.*

class Source {
    suspend fun member(): String? = "member "
}

suspend fun topLevel(): String? = "topLevel "

suspend fun <T> generic(value: T): T = value

suspend fun collect(source: Source): String {
    val first = source
        .member()!!
    val second =
        topLevel()!!
    val third = generic<String?>(
        "generic "
    )!!
    val fourth = source
        .member()!!
    val length = source
        .member()!!
        .length
    return first + second + third + fourth + length
}

fun box(): String {
    var result = ""
    suspend { result = collect(Source()) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    val expected = "member topLevel generic member 7"
    return if (result == expected) "OK" else result
}
