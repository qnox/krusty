import kotlin.coroutines.*

fun interface Greeter {
    suspend fun greet(name: String, times: Int): String
}

var result = "fail"

fun builder(c: suspend () -> String) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
}

fun box(): String {
    val greeter = object : Greeter {
        override suspend fun greet(name: String, times: Int): String = name.repeat(times)
    }
    builder { greeter.greet("c", 3) }
    return if (result == "ccc") "OK" else "wrong: $result"
}
