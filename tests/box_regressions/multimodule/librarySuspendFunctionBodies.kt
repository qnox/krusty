// A library's KLIB IR records suspend function parameter types (including extension suspend
// function types), calls through those suspend function values, suspend lambdas created inside
// library bodies, and suspend inline functions with crossinline suspend parameters.
// MODULE: lib
// FILE: SuspendFunctions.kt
package lib

suspend fun callSuspend(block: suspend (Int) -> Int): Int = block(1)

suspend fun callZero(block: suspend () -> String): String = block()

suspend fun makeZeroLambda(tag: String): String = callZero { tag }

class Holder(val base: Int) {
    suspend fun callExt(block: suspend Holder.(Int) -> Int): Int = block(1)
}

suspend fun makeSuspendLambda(x: Int): Int = callSuspend { it + x }

suspend fun drive(block: suspend (Int) -> String): String = block(2)

suspend inline fun runSuspend(crossinline block: suspend (Int) -> String): String =
    drive { block(it) }

// MODULE: main(lib)
// FILE: Main.kt
import lib.*
import kotlin.coroutines.*

var log = ""
var result = "not run"

suspend fun pause(): Unit = suspendCoroutine { it.resume(Unit) }

suspend fun run(): String {
    val first = callSuspend { it + 10 }
    if (first != 11) return "fail first:$first"
    val zero = makeZeroLambda("Z")
    if (zero != "Z") return "fail zero:$zero"
    val ext = Holder(5).callExt { base + it }
    if (ext != 6) return "fail ext:$ext"
    val made = makeSuspendLambda(20)
    if (made != 21) return "fail made:$made"
    val ran = runSuspend { v ->
        log += "a$v"
        pause()
        log += "b"
        "done:$v"
    }
    if (ran != "done:2" || log != "a2b") return "fail ran:$ran/$log"
    return "OK"
}

fun box(): String {
    suspend { result = run() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
