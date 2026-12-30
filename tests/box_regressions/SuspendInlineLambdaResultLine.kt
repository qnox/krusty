import kotlin.coroutines.*

suspend fun leaf(x: Int): Int = x

suspend inline fun <T> plain(name: String, block: () -> T): T {
    return block()
}

suspend inline fun twice(x: Int): Int {
    val y = x * 2
    return y + 1
}

suspend fun inLambda(a: Int): Int {
    val q = plain("n") { twice(a) }
    val z = leaf(q)
    return z
}

suspend fun nested(a: Int): Int {
    val q = plain("n") { plain("m") { twice(a) } }
    return leaf(q)
}

fun run(block: suspend () -> Int): Int {
    var result = -1
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val got = run { inLambda(1) } + run { nested(3) } * 10
    return if (got == 3 + 70) "OK" else "fail: $got"
}
