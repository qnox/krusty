import kotlin.coroutines.*

class Box(val cfg: String) {
    fun message(to: String, subject: String): suspend () -> String = {
        StringBuilder().apply {
            append(cfg)
            append(to)
            append(subject)
        }.toString()
    }
}

fun lengths(to: String): suspend () -> Int = { to.let { it.length + to.length } }

fun twice(to: String, from: String): suspend () -> Int = {
    to.let { a -> from.let { b -> a.length + b.length + to.length } }
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    if (run(Box("c").message("t", "s")) != "cts") return "fail message"
    if (run(lengths("abc")) != 6) return "fail lengths"
    if (run(twice("ab", "cde")) != 7) return "fail twice"
    return "OK"
}
