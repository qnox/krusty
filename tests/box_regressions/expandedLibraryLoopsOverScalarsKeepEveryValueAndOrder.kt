// WITH_STDLIB

var log = ""

fun traced(label: String, value: Int): Int {
    log += label
    return value
}

class Counted(private val count: Int, private val failAt: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var next = 0
        override fun hasNext(): Boolean = next < count
        override fun next(): Int {
            if (next == failAt) throw IllegalStateException("stop at $next")
            log += "n$next"
            return next++
        }
    }
}

class Bag<T> : AbstractMutableCollection<T>() {
    val kept = ArrayList<T>()
    override val size: Int get() = kept.size
    override fun add(element: T): Boolean {
        log += "a$element"
        return kept.add(element)
    }
    override fun iterator(): MutableIterator<T> = kept.iterator()
}

@Suppress("UNCHECKED_CAST")
fun <T> unchecked(list: List<Any?>): List<T> = list as List<T>

fun failure(block: () -> Any?): String =
    try {
        block()
        "none"
    } catch (e: ClassCastException) {
        "cast"
    } catch (e: NullPointerException) {
        "null"
    } catch (e: IllegalStateException) {
        "state " + e.message
    }

// The loops a library expands at the call, over a list that keeps its numbers.
fun expandedLoops(ints: ArrayList<Int>): String {
    if (ints.map { it * 2 } != listOf(-5000, -3000, -1000, 1000, 3000, 5000)) return "fail map"
    if (ints.filter { it > 0 } != listOf(500, 1500, 2500)) return "fail filter"
    if (ints.map { it + 1 }.filter { it % 2 != 0 }.size != 6) return "fail map filter"
    if (ints.filterNot { it > 0 }.sum() != -4500) return "fail filterNot"
    if (ints.mapNotNull { if (it > 0) it else null } != listOf(500, 1500, 2500)) return "fail mapNotNull"
    if (ints.mapIndexed { index, value -> index * value }.last() != 12500) return "fail mapIndexed"
    if (ints.count { it < 0 } != 3) return "fail count"
    if (ints.sumOf { it.toLong() } != 0L) return "fail sumOf"
    if (ints.first { it > 600 } != 1500) return "fail first"
    if (!ints.any { it == 2500 } || ints.all { it > 0 }) return "fail any all"
    if (ints.fold(0) { sum, value -> sum + value } != 0) return "fail fold"
    if (ints.maxOf { -it } != 2500) return "fail maxOf"
    if (ints.associateBy { it / 1000 }.size != 5) return "fail associateBy"
    if (ints.groupBy { it > 0 }[true] != listOf(500, 1500, 2500)) return "fail groupBy"
    if (ints.partition { it > 0 }.second.size != 3) return "fail partition"
    if (ints.flatMap { listOf(it, it) }.size != 12) return "fail flatMap"
    if (ints.zip(ints) { a, b -> a + b }.first() != -5000) return "fail zip"
    var seen = 0
    ints.forEach { seen += it }
    ints.forEachIndexed { index, value -> seen += index * value }
    if (seen != 17500) return "fail forEach $seen"
    return "OK"
}

// Every destination the copy can meet: a list, sets, and a collection of the program's own.
fun destinations(ints: ArrayList<Int>): String {
    if (ints.mapTo(ArrayList()) { it / 500 } != listOf(-5, -3, -1, 1, 3, 5)) return "fail mapTo list"
    if (ints.mapTo(HashSet()) { it / 3000 } != setOf(0)) return "fail mapTo set"
    if (ints.filterTo(LinkedHashSet()) { it < 0 }.toList() != listOf(-2500, -1500, -500)) return "fail filterTo set"
    log = ""
    val bag = ints.mapTo(Bag<Int>()) { it / 500 }
    if (bag.kept != listOf(-5, -3, -1, 1, 3, 5) || log != "a-5a-3a-1a1a3a5") return "fail mapTo bag $log"
    val objects: MutableList<Any> = ArrayList()
    ints.mapTo(objects) { it }
    objects.add("text")
    if (objects.size != 7 || objects[0] != -2500 || objects[6] != "text") return "fail mapTo objects"
    return "OK"
}

// Every source: a read-only list, a range, a set, an array, a sequence of the program's own.
fun sources(ints: ArrayList<Int>): String {
    if (listOf(1, 2, 3).map { it * it } != listOf(1, 4, 9)) return "fail listOf"
    if ((1..4).map { it * it } != listOf(1, 4, 9, 16)) return "fail range"
    if (setOf(3, 1, 2).map { it + 1 } != listOf(4, 2, 3)) return "fail set"
    if (intArrayOf(1, 2).map { it + 1 } != listOf(2, 3)) return "fail int array"
    if (arrayOf(1, 2).map { it + 1 } != listOf(2, 3)) return "fail array"
    if (ints.asSequence().map { it + 1 }.filter { it > 0 }.toList() != listOf(501, 1501, 2501)) return "fail sequence"
    val middle: List<Int> = ints.subList(1, 3)
    if (middle.map { it + 1 } != listOf(-1499, -499)) return "fail sublist"
    if (ints.asReversed().map { it + 1 }.first() != 2501) return "fail reversed view"
    log = ""
    if (Counted(3, -1).map { traced("m$it", it + 1) } != listOf(1, 2, 3)) return "fail own iterable"
    if (log != "n0m0n1m1n2m2") return "fail own iterable order $log"
    return "OK"
}

// Every scalar a box can hold, and the references around them.
fun scalars(): String {
    if (listOf(1L, Long.MIN_VALUE).map { it - 1 } != listOf(0L, Long.MAX_VALUE)) return "fail long"
    if (listOf(1.5, -0.0).map { it * 2 } != listOf(3.0, -0.0)) return "fail double"
    if (listOf(1.5f).map { it * 2 } != listOf(3.0f)) return "fail float"
    if (listOf('a', 'b').map { it + 1 } != listOf('b', 'c')) return "fail char"
    if (listOf(true, false).map { !it } != listOf(false, true)) return "fail boolean"
    if (listOf<Byte>(1, -128).map { (it - 1).toByte() } != listOf<Byte>(0, 127)) return "fail byte"
    if (listOf<Short>(1).map { (it + 1).toShort() } != listOf<Short>(2)) return "fail short"
    if (listOf(1u, UInt.MAX_VALUE).map { it + 1u } != listOf(2u, 0u)) return "fail uint"
    if (listOf("a", "b").map { it + it } != listOf("aa", "bb")) return "fail string"
    if (listOf(1, null, 3).map { it ?: -1 } != listOf(1, -1, 3)) return "fail nullable"
    if (listOf<Int?>(1, null).filter { it == null }.size != 1) return "fail nullable filter"
    if (listOf<Int?>(1, null).mapNotNull { it } != listOf(1)) return "fail nullable mapNotNull"
    return "OK"
}

// A value that left its loop as a reference is the value it was.
fun references(ints: ArrayList<Int>): String {
    val asAny: List<Any> = ints.map<Int, Any> { it }
    if (!asAny.all { it is Int } || asAny.any { it is Long }) return "fail is"
    if (asAny[0] != -2500 || asAny[0] == -2500L) return "fail equals"
    if (asAny.map { it.toString() } != listOf("-2500", "-1500", "-500", "500", "1500", "2500")) return "fail toString"
    if (asAny.map { it.hashCode() } != ints.map { it.hashCode() }) return "fail hashCode"
    val kept: Any = asAny[5]
    if (kept !== kept || asAny[0] === asAny[5]) return "fail identity"
    if (!ints.filter { it > 0 }.map<Int, Comparable<Int>> { it }.all { it.compareTo(0) > 0 }) return "fail comparable"
    if (ints.map<Int, Number> { it }.sumOf { it.toDouble() } != 0.0) return "fail number"
    if (ints.filterIsInstance<Int>().size != 6 || ints.filterIsInstance<String>().isNotEmpty()) return "fail filterIsInstance"
    if (ints.map { "$it" }.first() != "-2500") return "fail template"
    if (ints.filter { it.equals(500) } != listOf(500)) return "fail filter equals"
    return "OK"
}

// A lambda that never reads its element, reads it twice, or reads it late.
fun lambdas(ints: ArrayList<Int>): String {
    if (ints.map { 7 }.sum() != 42) return "fail unread"
    if (ints.map { it * it - it } [5] != 6247500) return "fail read twice"
    log = ""
    if (ints.take(2).map { traced("x", 1) + it } != listOf(-2499, -1499) || log != "xx") return "fail read late"
    return "OK"
}

// What the element's reader raises is raised where it was.
fun raisedByTheReader(): String {
    log = ""
    if (failure { Counted(3, 1).map { traced("m$it", it) } } != "state stop at 1") return "fail next throws"
    if (log != "n0m0") return "fail next throws order $log"
    return "OK"
}

// A list an unchecked cast calls List<Int> keeps whatever it holds, and a missing element is
// missed where the number is asked for.
fun uncheckedLists(): String {
    val strings = unchecked<Int>(arrayListOf<Any?>("a", "b"))
    if (strings.size != 2 || strings.toList().size != 2) return "fail unchecked copy"
    val holes = unchecked<Int>(arrayListOf<Any?>(1, null))
    log = ""
    if (failure { holes.map { traced("m", it) } } != "null" || log != "m") return "fail holes $log"
    if (unchecked<Any>(arrayListOf<Any?>(1, "b")).map { it.toString() } != listOf("1", "b")) return "fail any"
    return "OK"
}

fun box(): String {
    val ints = ArrayList<Int>()
    for (i in 0 until 6) ints.add(i * 1000 - 2500)
    val results = listOf(
        expandedLoops(ints),
        destinations(ints),
        sources(ints),
        scalars(),
        references(ints),
        lambdas(ints),
        raisedByTheReader(),
        uncheckedLists(),
    )
    return results.firstOrNull { it != "OK" } ?: "OK"
}
