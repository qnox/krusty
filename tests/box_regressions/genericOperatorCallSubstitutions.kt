private class Cell<T>(val value: T) {
    var operations = 0
}

private fun erase(value: Any?): Any? = value

fun verify(condition: Boolean) {
    if (!condition) throw IllegalStateException()
}

private inline operator fun <reified T> Cell<T>.plusAssign(value: T) { if (erase(value) is T) operations += 1 }
private inline operator fun <reified T> Cell<T>.minusAssign(value: T) { if (erase(value) is T) operations += 2 }
private inline operator fun <reified T> Cell<T>.timesAssign(value: T) { if (erase(value) is T) operations += 4 }
private inline operator fun <reified T> Cell<T>.divAssign(value: T) { if (erase(value) is T) operations += 8 }
private inline operator fun <reified T> Cell<T>.remAssign(value: T) { if (erase(value) is T) operations += 16 }

private inline operator fun <reified T> Cell<T>.get(index: Int): T {
    verify(index == 0 && erase(value) is T)
    operations += 32
    return value
}
private inline operator fun <reified T> Cell<T>.set(index: Int, value: T) {
    verify(index == 0 && erase(value) is T)
    operations += 64
}

private inline operator fun <reified T> Cell<T>.inc(): Cell<T> {
    verify(erase(value) is T)
    return Cell(value).also { it.operations = operations + 128 }
}
private inline operator fun <reified T> Cell<T>.unaryMinus(): T {
    verify(erase(value) is T)
    return value
}

private inline operator fun <reified T> Cell<T>.component1(): T {
    verify(erase(value) is T)
    return value
}
private inline infix fun <reified T> Cell<T>.holds(probe: Any?): Boolean = probe is T
private inline operator fun <reified T> Cell<T>.plus(count: Int): T {
    verify(count == 1 && erase(value) is T)
    return value
}

private class Interval<T>(val ends: List<T>)
private inline operator fun <reified T> Cell<T>.rangeTo(other: Cell<T>): Interval<T> {
    verify(erase(value) is T && erase(other.value) is T)
    return Interval(listOf(value, other.value))
}
private inline operator fun <reified T> Interval<T>.contains(value: T): Boolean =
    erase(value) is T && ends.contains(value)
private inline operator fun <reified T> Interval<T>.iterator(): Iterator<T> {
    verify(erase(ends.first()) is T)
    return ends.iterator()
}

private inline operator fun <reified T> Cell<T>.rangeTo(end: Int): Interval<Int> {
    verify(erase(value) is T)
    return Interval(listOf(end))
}

private fun localOperator(value: String): String {
    operator fun <T> List<T>.get(key: String): T {
        verify(key == "first")
        return first()
    }
    return listOf(value)["first"]
}

private class IndexedScope {
    private inline operator fun <reified T> Cell<T>.get(vararg indices: Int): T {
        verify(indices.size == 2 && indices[0] == 3 && indices[1] == 4 && erase(value) is T)
        return value
    }

    private inline operator fun <reified T> Cell<T>.set(vararg indices: Int, value: T) {
        verify(indices.size == 2 && indices[0] == 3 && indices[1] == 4 && erase(value) is T)
        operations++
    }

    private inline operator fun <reified T> Cell<T>.rangeTo(end: Long): Interval<Long> {
        verify(erase(value) is T)
        return Interval(listOf(end))
    }

    private inline operator fun <reified T> Interval<T>.contains(value: T): Boolean =
        erase(value) is T && ends.contains(value)

    private fun <T> pass(cell: Cell<T>): Cell<T> = cell

    fun run(): Boolean {
        val cell = Cell("OK")
        pass(cell)[3, 4] = pass(cell)[3, 4]
        return cell.operations == 1 && 2L in pass(cell)..2L
    }
}

private class Counter<T>(val value: T, val count: Int)
private class Counters(var item: Counter<String>) {
    operator fun get(index: Int): Counter<String> {
        verify(index == 0)
        return item
    }
    operator fun set(index: Int, value: Counter<String>) {
        verify(index == 0)
        item = value
    }
}
private class SafeCounters(val cells: Counters)

private class IncrementScope {
    private inline operator fun <reified T> Counter<T>.inc(): Counter<T> {
        verify(erase(value) is T)
        return Counter(value, count + 1)
    }

    private fun update(target: SafeCounters?): Counter<String>? = target?.cells[0]++

    fun run(): Boolean {
        val retained = SafeCounters(Counters(Counter("OK", 0)))
        val old = update(retained)
        return old?.count == 0 && retained.cells.item.count == 1 && update(null) == null
    }
}

private fun localIncrement(): Boolean {
    operator fun <T> Counter<T>.inc(): Counter<T> = Counter(value, count + 1)

    fun update(target: SafeCounters?): Counter<String>? = target?.cells[0]++

    val retained = SafeCounters(Counters(Counter("OK", 1)))
    val old = update(retained)
    return old?.count == 1 && retained.cells.item.count == 2 && update(null) == null
}

fun box(): String {
    if (localOperator("OK") != "OK") return "local operator"
    if (!IndexedScope().run()) return "member extension index"
    if (!IncrementScope().run() || !localIncrement()) return "safe indexed increment"
    var cell = Cell("OK")
    cell += "OK"
    cell -= "OK"
    cell *= "OK"
    cell /= "OK"
    cell %= "OK"
    val read = cell[0]
    cell[0] = read
    cell++
    if (cell.operations != 255 || -cell != "OK") return "mutation or unary convention"
    val (value) = cell
    if (value != "OK" || cell + 1 != "OK" || !(cell holds "OK") || (cell holds 42)) {
        return "destructuring, binary, or infix convention"
    }
    if ("OK" !in cell..Cell("other") || 2 !in cell..2) return "range membership"
    var joined = ""
    for (element in cell..Cell("!")) joined += element
    return if (joined == "OK!") "OK" else "iterator convention"
}
