// WITH_STDLIB
// A program class extending `AbstractMutableList` makes the stdlib iterator class a source implementor of
// `MutableListIterator`. `sortWith` on the runtime's own `ArrayList` must still reach the runtime's iterator,
// not the stdlib class's method, and the program's own list sorts through its `set`.
class Fixed(private val items: MutableList<Int>) : AbstractMutableList<Int>() {
    override val size: Int get() = items.size
    override fun get(index: Int): Int = items[index]
    override fun set(index: Int, element: Int): Int = items.set(index, element)
    override fun add(index: Int, element: Int) = items.add(index, element)
    override fun removeAt(index: Int): Int = items.removeAt(index)
}

fun box(): String {
    val own = Fixed(mutableListOf(3, 1, 2))
    own.sortWith(compareBy { it })
    if (own.toList() != listOf(1, 2, 3)) return "own: $own"
    val runtime: MutableList<Int> = mutableListOf(9, 4, 7)
    runtime.sortWith(compareBy { it })
    if (runtime != listOf(4, 7, 9)) return "runtime: $runtime"
    return "OK"
}
