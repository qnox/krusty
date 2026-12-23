
import kotlin.coroutines.*

class C {
    private val value = 1
    suspend fun m(): Int = value
    fun g(): suspend () -> Int = suspend { m() }
}

fun box(): String {
    var result = 0
    C().g().startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == 1) "OK" else "fail: $result"
}
