// WITH_ATOMICFU
import kotlinx.atomicfu.atomic

var trace = ""

fun mark(label: String, value: Int): Int {
    trace += label
    return value
}

fun markWide(label: String, value: Long): Long {
    trace += label
    return value
}

class Cell {
    private val n = atomic(1)
    private val wide = atomic(1L)

    fun add(): Int = n.addAndGet(mark("a", 2))

    fun addWide(): Long = wide.addAndGet(markWide("b", 2L))

    fun read(): Int = n.value

    fun readWide(): Long = wide.value
}

fun box(): String {
    val cell = Cell()
    val added = cell.add()
    val addedWide = cell.addWide()
    return "$trace $added ${cell.read()} $addedWide ${cell.readWide()}"
}
