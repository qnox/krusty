// FILE: lib.kt
suspend fun <T> pass(value: T): T = value

// FILE: main.kt
import kotlin.coroutines.*

var result = "fail"

fun builder(c: suspend () -> String) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
}

fun <T, R> adapt(source: List<T>, transform: suspend (T) -> R): suspend () -> String = {
    val out = ArrayList<R>()
    for (item in source) out.add(transform(item))
    pass(out).joinToString(",")
}

fun box(): String {
    builder(adapt(listOf(1, 2, 3)) { it.toString() + "!" })
    return if (result == "1!,2!,3!") "OK" else "wrong: $result"
}
