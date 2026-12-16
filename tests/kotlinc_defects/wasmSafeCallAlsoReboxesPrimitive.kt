import kotlin.coroutines.*

fun plain(value: Int?): Boolean {
    val original: Any? = value
    val returned: Any? = value?.also {}
    return returned === original
}

suspend fun suspended(value: Int?): Boolean {
    val original: Any? = value
    val returned: Any? = value?.also {}
    return returned === original
}

fun box(): String {
    val result = mutableListOf(plain(1000), plain(null))
    suspend { listOf(suspended(1000), suspended(null)) }.startCoroutine(
        Continuation(EmptyCoroutineContext) { result.addAll(it.getOrThrow()) }
    )
    val expected = listOf(true, true, true, true)
    return if (result == expected) "OK" else result.toString()
}
