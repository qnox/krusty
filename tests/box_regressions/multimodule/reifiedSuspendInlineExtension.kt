// MODULE: lib
// FILE: Library.kt
package fixtures

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

private suspend inline fun <T> privateYield(value: T): T =
    suspendCoroutineUninterceptedOrReturn { value }

class Reply(val value: Any?) {
    suspend fun unwrap(): Any? = suspendCoroutineUninterceptedOrReturn { value }

    suspend fun unwrapIndirect(): Any? = privateYield(value)
}

suspend inline fun <reified T> Reply.body(): T = unwrap() as T

suspend inline fun <reified T> Reply.bodyOrNull(): T? = unwrap() as? T

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

suspend fun text(response: Reply): String = response.body()

fun box(): String {
    val direct = await { Reply("direct").body<String>() }
    if (direct != "direct") return "fail direct: $direct"
    val number = await { Reply(42).body<Int>() }
    if (number != 42) return "fail number: $number"
    val viaFunction = await { text(Reply("function")) }
    if (viaFunction != "function") return "fail function: $viaFunction"
    val matched = await { Reply("match").bodyOrNull<String>() }
    if (matched != "match") return "fail matched: $matched"
    val mismatched = await { Reply(1).bodyOrNull<String>() }
    if (mismatched != null) return "fail mismatched: $mismatched"
    val indirect = await { Reply("indirect").unwrapIndirect() }
    if (indirect != "indirect") return "fail indirect: $indirect"
    return "OK"
}
