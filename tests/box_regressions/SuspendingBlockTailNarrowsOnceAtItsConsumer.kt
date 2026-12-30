import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

class Pause {
    var waiting: Continuation<Unit>? = null
}

interface Source {
    suspend fun words(prefix: String): List<String>
    suspend fun word(prefix: String): String
}

class Paused(private val slot: Pause) : Source {
    private suspend fun pause() = suspendCoroutineUninterceptedOrReturn<Unit> { continuation ->
        slot.waiting = continuation
        COROUTINE_SUSPENDED
    }

    override suspend fun words(prefix: String): List<String> {
        pause()
        return listOf(prefix + "1", prefix + "2")
    }

    override suspend fun word(prefix: String): String = prefix + "!"
}

suspend fun flat(source: Source, keys: List<String>): List<String> = keys.flatMap { key ->
    val prefix = key.trim()
    source.words(prefix)
}

suspend fun wide(source: Source, keys: List<String>): List<CharSequence> = keys.map { key ->
    val prefix = key.trim()
    source.word(prefix)
}

fun box(): String {
    val slot = Pause()
    var flatResult: List<String>? = null
    var wideResult: List<CharSequence>? = null
    val body: suspend () -> Unit = {
        val source = Paused(slot)
        flatResult = flat(source, listOf(" a ", "b"))
        wideResult = wide(source, listOf(" c ", "d"))
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    var resumed = 0
    while (flatResult == null) {
        val waiting = slot.waiting ?: return "did not suspend"
        slot.waiting = null
        waiting.resume(Unit)
        resumed++
    }
    if (resumed != 2) return "resumed $resumed"
    if (flatResult != listOf("a1", "a2", "b1", "b2")) return "wrong: $flatResult"
    return if (wideResult == listOf<CharSequence>("c!", "d!")) "OK" else "wrong wide: $wideResult"
}
