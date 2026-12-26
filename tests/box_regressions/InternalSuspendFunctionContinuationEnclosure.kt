import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Manager {
    internal suspend fun runBuild(x: Int): Int {
        val first = step(x)
        return first + step(first)
    }

    suspend fun step(x: Int): Int = x + 1
}

fun box(): String {
    var result = 0
    suspend { result = Manager().runBuild(1) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == 5) "OK" else "wrong: $result"
}
