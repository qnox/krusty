import kotlin.coroutines.*

suspend fun a() {}

suspend fun j9(xs: List<Int>) {
    a(); xs.forEach { i -> if (i == 1) return@forEach; error("x") }; a()
}

suspend fun j5(xs: List<Int>) {
    a(); xs.forEach s@{
        if (it == 1) return@s
        throw RuntimeException()
    }
    a()
}

suspend fun j10(xs: List<Int>) {
    a(); xs.forEach s@{ if (it == 1) return@s; throw RuntimeException() }; a()
}

fun box(): String {
    var done = false
    suspend {
        j9(listOf(1))
        j5(listOf(1))
        j10(listOf(1))
        done = true
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (done) "OK" else "Fail"
}
