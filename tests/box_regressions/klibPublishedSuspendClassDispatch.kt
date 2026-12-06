// MODULE: library
// FILE: Library.kt
package steps

open class Step<T>(private val fallback: T) {
    open suspend fun apply(value: T): T = fallback
}

class IdentityStep<T>(fallback: T) : Step<T>(fallback) {
    override suspend fun apply(value: T): T = value
}

fun base(): Step<String> = Step("base")
fun derived(): Step<String> = IdentityStep("wrong")

// MODULE: main(library)
// FILE: Main.kt
import kotlin.coroutines.*
import steps.*

fun box(): String {
    var result = "pending"
    val work: suspend () -> String = {
        val first = base().apply("wrong")
        if (first == "base") derived().apply("OK") else first
    }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
