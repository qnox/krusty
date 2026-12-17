open class OpenLongMC : MutableCollection<Long> {
    private val backing = mutableListOf(42L, 7L)
    override val size: Int get() = backing.size
    override fun contains(element: Long): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Long>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<Long> = backing.iterator()
    override fun add(element: Long): Boolean = backing.add(element)
    override fun addAll(elements: Collection<Long>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Long): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Long>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<Long>): Boolean = backing.retainAll(elements)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineLongMC(private val mc: MutableCollection<Long>) : MutableCollection<Long> {
    override val size: Int get() = mc.size
    override fun contains(element: Long): Boolean = mc.contains(element)
    override fun containsAll(elements: Collection<Long>): Boolean = mc.containsAll(elements)
    override fun isEmpty(): Boolean = mc.isEmpty()
    override fun iterator(): MutableIterator<Long> = mc.iterator()
    override fun add(element: Long): Boolean = mc.add(element)
    override fun addAll(elements: Collection<Long>): Boolean = mc.addAll(elements)
    override fun clear() = mc.clear()
    override fun remove(element: Long): Boolean = mc.remove(element)
    override fun removeAll(elements: Collection<Long>): Boolean = mc.removeAll(elements)
    override fun retainAll(elements: Collection<Long>): Boolean = mc.retainAll(elements)
}

abstract class AbstractLongBase : MutableCollection<Long> {
    override val size: Int get() = 0
    override fun containsAll(elements: Collection<Long>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Long> = mutableListOf<Long>().iterator()
    override fun add(element: Long): Boolean = false
    override fun addAll(elements: Collection<Long>): Boolean = false
    override fun clear() {}
    override fun remove(element: Long): Boolean = false
    override fun removeAll(elements: Collection<Long>): Boolean = false
    override fun retainAll(elements: Collection<Long>): Boolean = false
}

interface LongMCI : MutableCollection<Long> {
    override fun contains(element: Long): Boolean = element == 7L
}

class ImplLongMCI : AbstractLongBase(), LongMCI

open class OpenLongMap : Map<Long, String> {
    private val backing = mapOf(42L to "ok")
    override val entries: Set<Map.Entry<Long, String>> get() = backing.entries
    override val keys: Set<Long> get() = backing.keys
    override val size: Int get() = backing.size
    override val values: Collection<String> get() = backing.values
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun get(key: Long): String? = backing[key]
    override fun containsValue(value: String): Boolean = backing.containsValue(value)
    override fun containsKey(key: Long): Boolean = backing.containsKey(key)
}

object EmptyNothingList : List<Nothing> {
    override val size: Int get() = 0
    override fun isEmpty(): Boolean = true
    override fun contains(element: Nothing): Boolean = false
    override fun iterator(): Iterator<Nothing> = throw UnsupportedOperationException()
    override fun containsAll(elements: Collection<Nothing>): Boolean = elements.isEmpty()
    override fun get(index: Int): Nothing = throw IndexOutOfBoundsException()
    override fun indexOf(element: Nothing): Int = -1
    override fun lastIndexOf(element: Nothing): Int = -1
    override fun listIterator(): ListIterator<Nothing> = throw UnsupportedOperationException()
    override fun listIterator(index: Int): ListIterator<Nothing> = throw UnsupportedOperationException()
    override fun subList(fromIndex: Int, toIndex: Int): List<Nothing> = this
}

object NullableNothingList : List<Nothing?> {
    override val size: Int get() = 1
    override fun isEmpty(): Boolean = false
    override fun contains(element: Nothing?): Boolean = true
    override fun iterator(): Iterator<Nothing?> = throw UnsupportedOperationException()
    override fun containsAll(elements: Collection<Nothing?>): Boolean = true
    override fun get(index: Int): Nothing? = null
    override fun indexOf(element: Nothing?): Int = 0
    override fun lastIndexOf(element: Nothing?): Int = 0
    override fun listIterator(): ListIterator<Nothing?> = throw UnsupportedOperationException()
    override fun listIterator(index: Int): ListIterator<Nothing?> = throw UnsupportedOperationException()
    override fun subList(fromIndex: Int, toIndex: Int): List<Nothing?> = this
}

@Suppress("UNCHECKED_CAST")
fun checkWrongType(mc: MutableCollection<*>): Boolean {
    val raw = mc as MutableCollection<Any?>
    return !raw.contains("wrong") && !raw.remove("wrong")
}

@Suppress("UNCHECKED_CAST")
fun checkWrongMapKey(m: Map<*, String>): Boolean {
    val raw = m as Map<Any?, String>
    return raw.get("wrong") == null && !raw.containsKey("wrong")
}

fun box(): String {
    val openLong: MutableCollection<Long> = OpenLongMC()
    if (!openLong.remove(42L) || openLong.remove(99L) || !checkWrongType(openLong)) {
        return "fail openLong"
    }

    val inlineLong = InlineLongMC(mutableListOf(13L))
    val boxedInline: Collection<Long> = inlineLong
    if (inlineLong.size != 1 || boxedInline.size != 1 || !inlineLong.remove(13L) || !checkWrongType(inlineLong)) {
        return "fail inlineLong"
    }

    val implLong: MutableCollection<Long> = ImplLongMCI()
    if (!implLong.contains(7L) || implLong.contains(8L) || !checkWrongType(implLong)) {
        return "fail implLong"
    }

    val openMap: Map<Long, String> = OpenLongMap()
    if (openMap[42L] != "ok" || openMap[99L] != null || !checkWrongMapKey(openMap)) {
        return "fail openMap"
    }

    val emptyList: List<Any?> = EmptyNothingList
    if (emptyList.contains("x") || emptyList.contains(null)) return "fail empty contains"
    if (emptyList.indexOf("x") != -1 || emptyList.indexOf(null) != -1) return "fail empty indexOf"
    if (emptyList.lastIndexOf("x") != -1 || emptyList.lastIndexOf(null) != -1) {
        return "fail empty lastIndexOf"
    }

    val nullableList: List<Any?> = NullableNothingList
    if (!nullableList.contains(null) || nullableList.contains("x")) return "fail nullable contains"
    if (nullableList.indexOf(null) != 0 || nullableList.indexOf("x") != -1) {
        return "fail nullable indexOf"
    }
    if (nullableList.lastIndexOf(null) != 0 || nullableList.lastIndexOf("x") != -1) {
        return "fail nullable lastIndexOf"
    }

    return "OK"
}
