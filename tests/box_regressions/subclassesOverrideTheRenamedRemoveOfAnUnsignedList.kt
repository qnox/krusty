open class UInts : MutableList<UInt> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<UInt>): Boolean = false
    override fun addAll(index: Int, elements: Collection<UInt>): Boolean = false
    override fun add(index: Int, element: UInt) {}
    override fun add(element: UInt): Boolean = false
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<UInt> = TODO()
    override fun listIterator(): MutableListIterator<UInt> = TODO()
    override fun listIterator(index: Int): MutableListIterator<UInt> = TODO()
    override fun removeAt(index: Int): UInt = 1u
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<UInt> = this
    override fun set(index: Int, element: UInt): UInt = element
    override fun retainAll(elements: Collection<UInt>): Boolean = false
    override fun removeAll(elements: Collection<UInt>): Boolean = false
    override fun remove(element: UInt): Boolean = false
    override fun lastIndexOf(element: UInt): Int = -1
    override fun indexOf(element: UInt): Int = -1
    override fun containsAll(elements: Collection<UInt>): Boolean = false
    override fun contains(element: UInt): Boolean = false
    override fun get(index: Int): UInt = 1u
}

open class NextUInts : UInts() {
    override fun removeAt(index: Int): UInt = super.removeAt(index) + 1u
}

class LastUInts : NextUInts() {
    override fun removeAt(index: Int): UInt = super.removeAt(index) + 1u
}

open class ULongs : MutableList<ULong> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<ULong>): Boolean = false
    override fun addAll(index: Int, elements: Collection<ULong>): Boolean = false
    override fun add(index: Int, element: ULong) {}
    override fun add(element: ULong): Boolean = false
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<ULong> = TODO()
    override fun listIterator(): MutableListIterator<ULong> = TODO()
    override fun listIterator(index: Int): MutableListIterator<ULong> = TODO()
    override fun removeAt(index: Int): ULong = 2uL
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<ULong> = this
    override fun set(index: Int, element: ULong): ULong = element
    override fun retainAll(elements: Collection<ULong>): Boolean = false
    override fun removeAll(elements: Collection<ULong>): Boolean = false
    override fun remove(element: ULong): Boolean = false
    override fun lastIndexOf(element: ULong): Int = -1
    override fun indexOf(element: ULong): Int = -1
    override fun containsAll(elements: Collection<ULong>): Boolean = false
    override fun contains(element: ULong): Boolean = false
    override fun get(index: Int): ULong = 2uL
}

open class NextULongs : ULongs() {
    override fun removeAt(index: Int): ULong = super.removeAt(index) + 2uL
}

class LastULongs : NextULongs() {
    override fun removeAt(index: Int): ULong = super.removeAt(index) + 2uL
}

fun <T> removed(items: MutableList<T>): T = items.removeAt(0)

fun box(): String {
    if (removed(UInts()) != 1u) return "Fail UInts"
    if (removed(NextUInts()) != 2u) return "Fail NextUInts"
    if (removed(LastUInts()) != 3u) return "Fail LastUInts"
    if (removed(ULongs()) != 2uL) return "Fail ULongs"
    if (removed(NextULongs()) != 4uL) return "Fail NextULongs"
    if (removed(LastULongs()) != 6uL) return "Fail LastULongs"
    return "OK"
}
