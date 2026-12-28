// MODULE: lib
// FILE: Library.kt
package fixtures

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

open class Base {
    open suspend fun emit(value: Int): String = suspendCoroutineUninterceptedOrReturn { "base$value" }
}

class Derived : Base() {
    override suspend fun emit(value: Int): String = "derived:" + super.emit(value)
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = { result = Derived().emit(1) }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "derived:base1") "OK" else "FAIL: $result"
}
