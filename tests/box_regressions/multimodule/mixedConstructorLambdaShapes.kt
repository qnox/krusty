// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

data class Entry(val id: String)

fun interface Policy {
    suspend fun select(entries: List<Entry>): Set<String>?
}

class Pool(private val marker: Int, private val policy: Policy, private val clock: () -> Int = { 0 }) {
    suspend fun read(): String? = policy.select(listOf(Entry("OK")))?.singleOrNull()

    fun timestamp(): Int = marker + clock()
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun box(): String {
    val now = 2
    val mixed = Pool(1, policy = { entries -> entries.map { it.id }.toSet() }, clock = { now })
    val defaulted = Pool(1, policy = { entries -> entries.map { it.id }.toSet() })
    if (mixed.timestamp() != 3 || defaulted.timestamp() != 1) return "FAIL clock"
    var result = "FAIL coroutine"
    suspend { mixed.read() == "OK" && defaulted.read() == "OK" }.startCoroutine(
        Continuation(EmptyCoroutineContext) { result = if (it.getOrThrow()) "OK" else "FAIL policy" }
    )
    return result
}
