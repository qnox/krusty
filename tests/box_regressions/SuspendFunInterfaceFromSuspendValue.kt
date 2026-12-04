import kotlin.coroutines.*

fun interface Greeter {
    suspend fun greet(name: String, times: Int): String
}

var result = "fail"

fun builder(c: suspend () -> String) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
}

suspend fun greeting(name: String, times: Int): String = name.repeat(times)

fun box(): String {
    val suspending: suspend (String, Int) -> String = ::greeting
    builder { Greeter(suspending).greet("c", 3) }
    if (result != "ccc") return "function value: $result"

    builder { Greeter { name, times -> name.repeat(times) }.greet("d", 2) }
    return if (result == "dd") "OK" else "lambda: $result"
}
