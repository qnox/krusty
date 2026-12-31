// WITH_STDLIB
// A class over `AbstractMutableList<Int>` that declares `removeAt`: the Java entry `remove(int)` takes
// the position and answers the element unboxed, while `remove(Integer)` removes by value and takes
// the box so it does not collide with it; `remove(Object)` reaches it and accepts null.
class Fixed(private val items: MutableList<Int>) : AbstractMutableList<Int>() {
    override val size: Int get() = items.size
    override fun get(index: Int): Int = items[index]
    override fun set(index: Int, element: Int): Int = items.set(index, element)
    override fun add(index: Int, element: Int) = items.add(index, element)
    override fun removeAt(index: Int): Int = items.removeAt(index)
}

fun box(): String {
    val list = Fixed(mutableListOf(10, 20, 30, 40))
    val removedAt: Int = list.removeAt(1)
    if (removedAt != 20) return "removeAt: $removedAt"
    if (!list.remove(30)) return "remove by value: $list"
    if (list.remove(99)) return "remove absent: $list"
    @Suppress("UNCHECKED_CAST")
    val erased = list as MutableCollection<Any?>
    if (erased.remove(null)) return "remove null: $list"
    if (erased.remove("x")) return "remove foreign: $list"
    if (!erased.remove(40)) return "remove boxed: $list"
    if (list.toList() != listOf(10)) return "content: $list"
    return "OK"
}
