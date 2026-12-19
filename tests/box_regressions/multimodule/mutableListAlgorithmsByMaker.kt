// `plusAssign` on a `MutableList` runs on whoever made the list. The library declares a list of
// its own that stores its elements itself, and this unit also makes lists the runtime owns, so a
// `MutableList`-typed receiver may be either, and each takes `+=` through its own `add`/`addAll`.
// MODULE: lib
class Tracked : MutableList<Int> {
    private val backing = ArrayList<Int>()
    var adds = 0
    override val size: Int get() = backing.size
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun contains(element: Int): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Int>): Boolean = backing.containsAll(elements)
    override fun get(index: Int): Int = backing[index]
    override fun indexOf(element: Int): Int = backing.indexOf(element)
    override fun lastIndexOf(element: Int): Int = backing.lastIndexOf(element)
    override fun iterator(): MutableIterator<Int> = backing.iterator()
    override fun listIterator(): MutableListIterator<Int> = backing.listIterator()
    override fun listIterator(index: Int): MutableListIterator<Int> = backing.listIterator(index)
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Int> = backing.subList(fromIndex, toIndex)
    override fun add(element: Int): Boolean {
        adds++
        return backing.add(element)
    }
    override fun add(index: Int, element: Int) {
        adds++
        backing.add(index, element)
    }
    override fun addAll(index: Int, elements: Collection<Int>): Boolean = backing.addAll(index, elements)
    override fun addAll(elements: Collection<Int>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Int): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Int>): Boolean = backing.removeAll(elements)
    override fun removeAt(index: Int): Int = backing.removeAt(index)
    override fun retainAll(elements: Collection<Int>): Boolean = backing.retainAll(elements)
    override fun set(index: Int, element: Int): Int = backing.set(index, element)
}

fun tracked(vararg values: Int): MutableList<Int> {
    val list = Tracked()
    for (value in values) list.add(value)
    return list
}

fun addsOf(list: MutableList<Int>): Int = (list as Tracked).adds

// MODULE: main(lib)
fun contents(list: List<Int>): String {
    var text = ""
    for (index in 0 until list.size) text += list[index].toString() + ","
    return text
}

fun grow(list: MutableList<Int>): String {
    list += 9
    list += listOf(7, 8)
    return contents(list)
}

fun box(): String {
    val runtime = grow(mutableListOf(1, 3, 2))
    if (runtime != "1,3,2,9,7,8,") return "Fail runtime list: $runtime"
    val program = tracked(1, 3, 2)
    val grown = grow(program)
    if (grown != "1,3,2,9,7,8,") return "Fail program list: $grown"
    if (addsOf(program) != 4) return "Fail program adds: ${addsOf(program)}"
    return "OK"
}
