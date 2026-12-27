// WITH_STDLIB
// FILE: Scenario.kt
class Scenario(private val arrivals: (Long) -> List<Int>) {
    private val waiting = mutableListOf<Int>()

    fun pass(now: Long): List<Int> {
        waiting += arrivals(now)
        return waiting.toList()
    }
}

fun box(): String {
    val seen = Scenario { listOf(it.toInt(), 2) }.pass(7)
    if (seen != listOf(7, 2)) return "property invoke: $seen"
    val fromFile = otherFileArrivals(1)(2)
    if (fromFile != listOf(1)) return "private function: $fromFile"
    return "OK"
}

// FILE: Other.kt
private fun arrivals(seed: Long): (Long) -> List<Int> = { listOf(seed.toInt()) }

fun otherFileArrivals(seed: Long): (Long) -> List<Int> = arrivals(seed)
