// A dependency body that declares a local suspend function, capturing a variable and suspending
// inside it, runs on every lane: on Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
import kotlin.coroutines.*

private var parked: Continuation<Int>? = null

private suspend fun park(): Int = suspendCoroutine { parked = it }

private suspend fun readLine(n: Int): Int {
    var seen = 0
    suspend fun step(x: Int): Int {
        seen += x
        return park() + n
    }
    val a = step(1)
    val b = step(2)
    return a + b + seen
}

fun runIt(n: Int): Int {
    var r = -1
    val body: suspend () -> Unit = { r = readLine(n) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { })
    parked!!.resume(100)
    parked!!.resume(200)
    return r
}

// MODULE: main(lib)
fun box(): String {
    val result = runIt(10)
    return if (result == 323) "OK" else "FAIL $result"
}
