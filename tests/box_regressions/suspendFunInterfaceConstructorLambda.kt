// WITH_STDLIB
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun interface Policy {
    suspend fun select(entries: List<String>): Set<String>?
}

class Positional(val policy: Policy, val clock: () -> Int = { 0 })
class Named(val policy: Policy)
class Defaulted(val policy: Policy, val clock: () -> Int = { 0 })

fun box(): String {
    val positional = Positional({ entries -> entries.map { it }.toSet() })
    val named = Named(policy = { entries -> entries.toSet() })
    val defaulted = Defaulted(policy = { entries -> entries.toSet() }, clock = { 3 })
    var result = "FAIL coroutine"
    suspend {
        positional.policy.select(listOf("O")) == setOf("O") &&
            named.policy.select(listOf("K")) == setOf("K") &&
            defaulted.policy.select(listOf("X")) == setOf("X") && defaulted.clock() == 3
    }.startCoroutine(
        Continuation(EmptyCoroutineContext) { result = if (it.getOrThrow()) "OK" else "FAIL policy" }
    )
    return result
}
