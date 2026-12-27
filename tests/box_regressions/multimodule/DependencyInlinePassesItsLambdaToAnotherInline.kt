// A library inline function calls another inline function taking a lambda and passes its own
// lambda parameter through it. The consumer expands the library's function from its KLIB
// template, where the nested call splices a function parameter, with a plain lambda and with a
// lambda that suspends.
// MODULE: lib
inline fun <R> pick(block: () -> R): R = run { block() }

inline fun total(values: List<Int>, transform: (Int) -> Int): Int = values.sumOf { transform(it) }

suspend fun delayed(value: Int): Int = value

// MODULE: main(lib)
import kotlin.coroutines.*

fun box(): String {
    val picked = pick { 3 }
    if (picked != 3) return "pick: $picked"
    val sum = total(listOf(1, 2, 3)) { it * 10 }
    if (sum != 60) return "total: $sum"
    var suspended = -1
    val body: suspend () -> Unit = { suspended = pick { delayed(7) } + 1 }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (suspended == 8) "OK" else "suspended: $suspended"
}
