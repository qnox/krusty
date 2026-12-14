// MODULE: lib
// FILE: Library.kt
package fixtures

import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.Continuation
import kotlin.coroutines.ContinuationInterceptor

interface Timer {
    fun schedule(): String
}

abstract class Dispatcher : AbstractCoroutineContextElement(ContinuationInterceptor), ContinuationInterceptor {
    override fun <T> interceptContinuation(continuation: Continuation<T>): Continuation<T> = continuation
}

abstract class Loop : Dispatcher()

class LoopImpl : Loop(), Timer {
    override fun schedule(): String = "scheduled"
}

fun newLoop(): Loop = LoopImpl()

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext

fun box(): String {
    val loop = newLoop()
    val element: CoroutineContext.Element = loop
    if (element.get(ContinuationInterceptor) !== loop) return "fail element get"
    val context: CoroutineContext = loop
    if (context[ContinuationInterceptor] !== loop) return "fail context get"
    if ((loop as Timer).schedule() != "scheduled") return "fail schedule"
    if (element.minusKey(ContinuationInterceptor) !== EmptyCoroutineContext) return "fail minusKey"
    return "OK"
}
