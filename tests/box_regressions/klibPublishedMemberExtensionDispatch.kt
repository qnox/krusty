// MODULE: library
// FILE: Library.kt
package memberextensions

abstract class Step<T> {
    abstract fun T.apply(value: T): T
    abstract suspend fun T.combine(value: T): T
}

private class FirstStep<T> : Step<T>() {
    override fun T.apply(value: T): T = this
    override suspend fun T.combine(value: T): T = this
}

private class LastStep<T> : Step<T>() {
    override fun T.apply(value: T): T = value
    override suspend fun T.combine(value: T): T = value
}

fun first(): Step<String> = FirstStep()
fun last(): Step<String> = LastStep()

// MODULE: main(library)
// FILE: Main.kt
import kotlin.coroutines.*
import memberextensions.*

fun box(): String {
    val initial = first().run { "O".apply("wrong") }
    if (initial != "O") return "initial: $initial"
    val terminal = last().run { "wrong".apply("K") }
    if (terminal != "K") return "terminal: $terminal"
    var result = "pending"
    val work: suspend () -> String = {
        val left = first().run { initial.combine("wrong") }
        val right = last().run { "wrong".combine(terminal) }
        left + right
    }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
