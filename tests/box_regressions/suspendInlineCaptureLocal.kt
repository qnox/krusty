import kotlin.coroutines.*

private class Item {
    suspend fun combine(value: String): String = value
}

private fun item() = Item()

fun box(): String {
    val initial = StringBuilder().append("OK").toString()
    var result = "pending"
    val work: suspend () -> String = {
        val left = item().run { combine(initial) }
        left
    }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
