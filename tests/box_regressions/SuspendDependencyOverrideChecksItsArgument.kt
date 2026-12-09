// A class overriding a dependency interface's `suspend` member with a parameter that erases
// differently is entered through a bridge that casts the argument, as for any other override: a
// foreign argument throws `ClassCastException` before it reaches the narrower body, while a
// `Result` argument erases alike and is not tested.
// WITH_STDLIB
// MODULE: lib
interface Handler<T> {
    suspend fun handle(value: T): String
}

interface Resumer<T> {
    suspend fun resume(result: Result<T>): String
}

// MODULE: main(lib)
import kotlin.coroutines.*

class Lengths : Handler<String> {
    override suspend fun handle(value: String): String = "length ${value.length}"
}

class Counts : Resumer<Int> {
    override suspend fun resume(result: Result<Int>): String = "success ${result.isSuccess}"
}

fun run(body: suspend () -> String): String {
    var outcome: Result<String>? = null
    body.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrElse { e -> e::class.simpleName ?: "?" }
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val handler = Lengths() as Handler<Any?>
    val typed = run { handler.handle("abc") }
    if (typed != "length 3") return "typed: $typed"
    val foreign = run { handler.handle(42) }
    if (foreign != "ClassCastException") return "foreign: $foreign"
    val resumer = Counts() as Resumer<Any?>
    val result = run { resumer.resume(Result.success("x")) }
    if (result != "success true") return "result: $result"
    return "OK"
}
