// MODULE: lib
// FILE: Library.kt
package fixture

// A library whose public functions run through a file-private class, as a standard library
// allocator does: the class keeps a collection of its own nested class behind an unchecked cast,
// constructs an anonymous object in its initializer, declares a member extension with a default
// argument, and is held by a file-private top-level property.
private class Pool {
    class Segment(val size: Int)

    val segments: MutableList<Segment> = ArrayList<Any?>() as MutableList<Segment>

    private val counter = object {
        var issued = 0
        fun next(): Int = ++issued
    }

    fun ticket(): Int = counter.next()

    fun Int.roundedUp(step: Int = 8): Int = (this + step - 1) / step * step

    fun reserve(size: Int, step: Int = 8): Int {
        segments.add(Segment(size.roundedUp(step)))
        return segments.last().size
    }

    fun reserved(): Int = segments.sumOf { it.size }

    fun reserveDefault(size: Int): Int = size.roundedUp()
}

private val pool = Pool()

fun reserve(size: Int): Int = pool.reserve(size)

fun reserveBy(size: Int, step: Int): Int = pool.reserve(size, step)

fun roundDefault(size: Int): Int = pool.reserveDefault(size)

fun reservedTotal(): Int = pool.reserved()

fun segmentCount(): Int = pool.segments.size

fun nextTicket(): Int = pool.ticket()

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    if (reserve(3) != 8) return "reserve: ${reserve(3)}"
    if (reserveBy(5, 4) != 8) return "reserve by"
    if (roundDefault(9) != 16) return "default step"
    if (segmentCount() != 2) return "segments: ${segmentCount()}"
    if (reservedTotal() != 16) return "total: ${reservedTotal()}"
    if (nextTicket() != 1 || nextTicket() != 2) return "tickets"
    return "OK"
}
