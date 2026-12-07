// MODULE: library
// FILE: Library.kt
package memberextensions

interface Tap {
    suspend fun String.tap(): String = this
}

private object DefaultTap : Tap
private object OverrideTap : Tap {
    override suspend fun String.tap(): String = "K"
}

fun defaultTap(): Tap = DefaultTap
fun overrideTap(): Tap = OverrideTap

// MODULE: main(library)
// FILE: Main.kt
import kotlin.coroutines.*
import memberextensions.*

private suspend fun applyTap(tap: Tap, value: String): String = tap.run { value.tap() }

fun box(): String {
    var result = "pending"
    val work: suspend () -> String = {
        val inherited = applyTap(defaultTap(), "O")
        val overridden = applyTap(overrideTap(), "wrong")
        inherited + overridden
    }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
