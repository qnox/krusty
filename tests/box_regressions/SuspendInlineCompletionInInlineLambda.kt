import kotlin.coroutines.*

suspend fun leaf(x: Int): Int = x

suspend inline fun <T> plain(name: String, block: () -> T): T {
    return block()
}

suspend inline fun call(x: Int): Int {
    val y = leaf(x)
    return y + 1
}

suspend fun inLambda(a: Int): Int {
    val q = plain("n") { call(a) }
    val z = leaf(q)
    return z
}

suspend fun direct(a: Int): Int {
    val q = call(a)
    return q
}

suspend fun nested(a: Int): Int {
    val q = plain("n") { plain("m") { call(a) } }
    return leaf(q)
}

fun run(block: suspend () -> Int): Int {
    var result = -1
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val got = run { inLambda(1) } + run { direct(2) } * 10 + run { nested(3) } * 100
    return if (got == 2 + 30 + 400) "OK" else "fail: $got"
}
