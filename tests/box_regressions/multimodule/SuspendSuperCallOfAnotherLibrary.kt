// MODULE: base
// FILE: Base.kt
package base

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

open class Base {
    open suspend fun send(text: String): String = suspendCoroutineUninterceptedOrReturn { "base:$text" }
}

// MODULE: derived(base)
// FILE: Derived.kt
package derived

import base.Base

class Derived : Base() {
    override suspend fun send(text: String): String {
        val reply = super.send(text)
        return "derived($reply)"
    }
}

// MODULE: main(base, derived)
// FILE: main.kt
import derived.Derived
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val sent = await { Derived().send("x") }
    return if (sent == "derived(base:x)") "OK" else "FAIL: $sent"
}
