// A library suspend function whose expression body is an inline call whose lambda suspends and
// then returns from the function (Ktor's `HttpStatement.fetchResponse`): the body is
// `return <block that always returns>`, and on Native and Wasm the library's body is lowered from
// its KLIB.
// MODULE: lib
import kotlin.coroutines.*

inline fun <T> guard(block: () -> T): T = block()

private var parked: Continuation<String>? = null

suspend fun park(): String = suspendCoroutine { parked = it }

suspend fun fetch(): String = guard {
    val first = park()
    return first + "!"
}

fun resumeParked(value: String) = parked!!.resume(value)

// MODULE: main(lib)
import kotlin.coroutines.*

fun box(): String {
    var result = "none"
    val body: suspend () -> Unit = { result = fetch() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    resumeParked("OK")
    return if (result == "OK!") "OK" else "FAIL $result"
}
