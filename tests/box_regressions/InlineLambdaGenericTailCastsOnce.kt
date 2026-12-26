// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

interface Source {
    fun <T> any(): T
    fun names(): List<String>
    suspend fun load(): List<String>
}

class Fixed : Source {
    @Suppress("UNCHECKED_CAST")
    override fun <T> any(): T = listOf("a", "b") as T
    override fun names(): List<String> = listOf("c")
    override suspend fun load(): List<String> = suspendCoroutineUninterceptedOrReturn { x ->
        x.resume(listOf("d"))
        COROUTINE_SUSPENDED
    }
}

fun viaGeneric(p: Source): List<String> = listOf(1, 2).flatMap { p.any<List<String>>() }

fun viaPlain(p: Source): List<String> = listOf(1).flatMap { p.names() }

fun viaBranch(p: Source): List<String> =
    listOf(1, 2).flatMap { if (it > 1) p.any<List<String>>() else emptyList() }

suspend fun viaSuspension(p: Source): List<String> = listOf(1).flatMap { p.load() }

fun box(): String {
    val p = Fixed()
    val got = viaGeneric(p).joinToString("") + viaPlain(p).joinToString("") + viaBranch(p).joinToString("")
    if (got != "ababcab") return "Fail: $got"
    var result: List<String>? = null
    val completion = object : Continuation<List<String>> {
        override val context: CoroutineContext = EmptyCoroutineContext
        override fun resumeWith(value: Result<List<String>>) {
            result = value.getOrThrow()
        }
    }
    val suspended: suspend () -> List<String> = { viaSuspension(p) }
    val started = suspended.startCoroutineUninterceptedOrReturn(completion)
    val answer = if (started === COROUTINE_SUSPENDED) result else started
    return if (answer == listOf("d")) "OK" else "Fail: $answer"
}
