import kotlin.coroutines.*

suspend fun sameBox(value: Int?): Boolean {
    val original: Any? = value
    return value?.let {
        val boxed: Any = it
        boxed === original
    } ?: false
}

fun box(): String {
    var shared: Boolean? = null
    suspend { sameBox(1000) }.startCoroutine(
        Continuation(EmptyCoroutineContext) { shared = it.getOrThrow() }
    )
    return if (shared == false) "OK" else "unexpected identity: $shared"
}
