// WITH_STDLIB
// A `for` loop over a list, a mutable list, a set, a map's entries, a sequence and a class of the
// program that implements Iterable: the elements, nested loops, a loop that returns early, a loop
// whose list changes, and the exception a changed list raises.
class Countdown(val from: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var next = from
        override fun hasNext() = next > 0
        override fun next() = next--
    }
}

fun firstOver(xs: List<Int>, limit: Int): Int {
    for (x in xs) if (x > limit) return x
    return -1
}

fun box(): String {
    var s = 0
    for (x in listOf(1, 2, 3)) s += x
    if (s != 6) return "list $s"
    val m = mutableListOf(4, 5, 6)
    for (x in m) s += x
    if (s != 21) return "mutable $s"
    for (x in setOf(7, 8)) s += x
    if (s != 36) return "set $s"
    for ((k, v) in mapOf(1 to 10, 2 to 20)) s += k + v
    if (s != 69) return "map $s"
    for (x in sequenceOf(1, 2)) s += x
    if (s != 72) return "sequence $s"
    for (x in Countdown(3)) s += x
    if (s != 78) return "program iterable $s"
    var pairs = 0
    for (a in listOf(1, 2, 3)) for (b in listOf(1, 2, 3)) pairs += a * b
    if (pairs != 36) return "nested $pairs"
    if (firstOver(listOf(1, 5, 9), 4) != 5 || firstOver(listOf(1), 4) != -1) return "early return"
    var count = 0
    for (x in emptyList<Int>()) count++
    if (count != 0) return "empty"
    val changing = mutableListOf(1, 2, 3)
    try {
        for (x in changing) if (x == 1) changing.add(9)
        return "no exception"
    } catch (e: ConcurrentModificationException) {
    }
    val shrinking = mutableListOf(1, 2, 3)
    var seen = 0
    for (x in shrinking) { seen++; if (x == 2) shrinking.remove(3) }
    if (seen != 2) return "shrinking $seen"
    var total = 0
    for (round in 0 until 3) for (x in listOf(round, round + 1)) total += x
    if (total != 9) return "rounds $total"
    return "OK"
}
