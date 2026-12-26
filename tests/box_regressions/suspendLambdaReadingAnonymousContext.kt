// LANGUAGE: +ContextParameters
// WITH_STDLIB
// WITH_COROUTINES

import kotlin.coroutines.*

interface Context {
    val name: String
}

context(_: Context)
fun describe(): String = contextOf<Context>().name

fun run(block: suspend context(Context) () -> String): String {
    var result = "none"
    val context = object : Context {
        override val name = "OK"
    }
    val body: suspend () -> String = { block(context) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String = run { describe() }
