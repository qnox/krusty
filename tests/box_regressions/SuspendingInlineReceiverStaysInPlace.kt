import kotlin.coroutines.*

class Doc(val n: Int)
class Cap(val n: Int)

fun toCap(d: Doc): Cap = Cap(d.n)

suspend fun load(): List<Doc> = listOf(Doc(1), Doc(2))

suspend fun chained(): List<Cap> =
    load()
        .map(::toCap)

suspend fun withLambda(): List<Cap> =
    load()
        .map { toCap(it) }

suspend fun filtered(): List<Cap> =
    load()
        .filter { it.n > 1 }
        .map(::toCap)

fun box(): String {
    var result = ""
    val body: suspend () -> Unit = {
        result = (chained().sumOf { it.n } * 100 + withLambda().size * 10 + filtered().size).toString()
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "321") "OK" else "fail $result"
}
