// `plusAssign` on a `MutableList` runs on whoever made the list. The library declares a list of
// its own that stores its elements itself, and this unit also makes lists the runtime owns, so a
// `MutableList`-typed receiver may be either, and each takes `+=` through its own `add`/`addAll`.
// MODULE: lib
class Tracked : MutableList<Int> {
    private var items = IntArray(16)
    private var count = 0
    var adds = 0
    override val size: Int get() = count
    override fun isEmpty(): Boolean = count == 0
    override fun contains(element: Int): Boolean = indexOf(element) >= 0
    override fun containsAll(elements: Collection<Int>): Boolean = elements.all { contains(it) }
    override fun get(index: Int): Int = items[index]
    override fun indexOf(element: Int): Int {
        for (index in 0 until count) if (items[index] == element) return index
        return -1
    }
    override fun lastIndexOf(element: Int): Int {
        for (index in count - 1 downTo 0) if (items[index] == element) return index
        return -1
    }
    override fun iterator(): MutableIterator<Int> = throw UnsupportedOperationException()
    override fun listIterator(): MutableListIterator<Int> = throw UnsupportedOperationException()
    override fun listIterator(index: Int): MutableListIterator<Int> = throw UnsupportedOperationException()
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Int> = throw UnsupportedOperationException()
    override fun add(element: Int): Boolean {
        add(count, element)
        return true
    }
    override fun add(index: Int, element: Int) {
        adds++
        if (count == items.size) items = items.copyOf(count * 2)
        for (at in count downTo index + 1) items[at] = items[at - 1]
        items[index] = element
        count++
    }
    override fun addAll(index: Int, elements: Collection<Int>): Boolean = throw UnsupportedOperationException()
    override fun addAll(elements: Collection<Int>): Boolean {
        for (element in elements) items[count++] = element
        return elements.isNotEmpty()
    }
    override fun clear() { count = 0 }
    override fun remove(element: Int): Boolean = throw UnsupportedOperationException()
    override fun removeAll(elements: Collection<Int>): Boolean = throw UnsupportedOperationException()
    override fun removeAt(index: Int): Int = throw UnsupportedOperationException()
    override fun retainAll(elements: Collection<Int>): Boolean = throw UnsupportedOperationException()
    override fun set(index: Int, element: Int): Int {
        val previous = items[index]
        items[index] = element
        return previous
    }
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
