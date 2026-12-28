// WITH_STDLIB

// A walk over a list, by every shape a list has and across the changes a walk can see.

enum class Colour { RED, GREEN, BLUE }

class Countdown(private val from: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var at = from
        override fun hasNext() = at > 0
        override fun next() = at--
    }
}

fun sumOfInts(xs: List<Int>): Int { var s = 0; for (x in xs) s = s * 7 + x; return s }

fun joined(xs: List<Any?>): String { var s = ""; for (x in xs) s += "$x;"; return s }

fun walked(xs: Iterable<Int>): Int { var s = 0; for (x in xs) s = s * 7 + x; return s }

fun <T> byHand(xs: List<T>): String {
    val it = xs.iterator()
    var s = ""
    while (it.hasNext()) s += "${it.next()};"
    return s
}

inline fun raises(block: () -> Unit): String = try {
    block()
    "nothing"
} catch (e: ConcurrentModificationException) {
    "concurrent"
} catch (e: NoSuchElementException) {
    "none"
}

fun box(): String {
    val fixed = listOf(1, 2, 300)
    val growable = mutableListOf(1, 2, 300)
    val expected = 1 * 49 + 2 * 7 + 300
    if (sumOfInts(fixed) != expected) return "read-only ${sumOfInts(fixed)}"
    if (sumOfInts(growable) != expected) return "growable ${sumOfInts(growable)}"
    if (walked(fixed) != expected || walked(growable) != expected) return "iterable"
    if (sumOfInts(growable.subList(1, 3)) != 2 * 7 + 300) return "view"
    if (sumOfInts(emptyList()) != 0 || sumOfInts(mutableListOf()) != 0) return "empty"
    if (walked(Countdown(3)) != 3 * 49 + 2 * 7 + 1) return "own iterator ${walked(Countdown(3))}"
    if (joined(fixed) != "1;2;300;" || joined(growable) != "1;2;300;") return "boxes"
    if (byHand(listOf("a", null)) != "a;null;") return "references"
    if (byHand(arrayListOf("b", "c")) != "b;c;") return "growable references"
    if (byHand(Colour.entries) != "RED;GREEN;BLUE;") return "entries"
    if (byHand(List(3) { it * 1000 }) != "0;1000;2000;") return "built"

    var reading = fixed.listIterator()
    if (reading.next() != 1 || reading.previous() != 1 || reading.next() != 1) return "back"

    // `set` writes where the last step was, and the walk goes on.
    val written = mutableListOf(1, 2, 3)
    val writer = written.listIterator()
    while (writer.hasNext()) {
        val x: Int = writer.next()
        writer.set(x * 10)
    }
    if (written != listOf(10, 20, 30)) return "set $written"

    // A write that changes what the list keeps is seen by the walk under way.
    val mixed = mutableListOf<Any?>(1, 2, 3)
    var seen = ""
    for (x in mixed) {
        seen += "$x;"
        if (x == 1) mixed[2] = "three"
    }
    if (seen != "1;2;three;") return "converted $seen"

    val added = mutableListOf(1, 2, 3)
    var steps = 0
    val add = raises { for (x in added) { steps += x; added.add(4) } }
    if (add != "concurrent" || steps != 1) return "add $add $steps"

    val removed = mutableListOf(1, 2, 3)
    val remove = raises { for (x in removed) removed.removeAt(0) }
    if (remove != "concurrent") return "remove $remove"

    val past = fixed.iterator()
    repeat(3) { past.next() }
    val after = raises { val x: Int = past.next() }
    if (after != "none") return "read-only end $after"
    val pastGrowable = growable.iterator()
    repeat(3) { pastGrowable.next() }
    val afterGrowable = raises { pastGrowable.next() }
    if (afterGrowable != "none") return "growable end $afterGrowable"
    return "OK"
}
