// A map or a set of the standard library compared with one a program class implements reads that
// class's own size, entries, keys and values, in both directions.
class Slot(override val key: String, private var held: Int) : MutableMap.MutableEntry<String, Int> {
    override val value: Int get() = held
    override fun setValue(newValue: Int): Int {
        val old = held
        held = newValue
        return old
    }
    override fun equals(other: Any?): Boolean =
        other is Map.Entry<*, *> && "${other.key}=${other.value}" == "$key=$value"
    override fun hashCode(): Int = key.hashCode() xor value
}

class Table : AbstractMutableMap<String, Int>() {
    private val slots = mutableListOf<Slot>()
    private val held = LinkedHashSet<MutableMap.MutableEntry<String, Int>>()
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>> get() = held
    override fun put(key: String, value: Int): Int? {
        for (slot in slots) if (slot.key == key) return slot.setValue(value)
        val slot = Slot(key, value)
        slots.add(slot)
        held.add(slot)
        return null
    }
}

class Fact(override val key: String, override val value: Int) : Map.Entry<String, Int> {
    override fun equals(other: Any?): Boolean =
        other is Map.Entry<*, *> && "${other.key}=${other.value}" == "$key=$value"
    override fun hashCode(): Int = key.hashCode() xor value
}

class Facts(private val held: List<Fact>) : AbstractSet<Map.Entry<String, Int>>() {
    override val size: Int get() = held.size
    override fun iterator(): Iterator<Map.Entry<String, Int>> = held.iterator()
}

class Fixed : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> = Facts(listOf(Fact("a", 1), Fact("b", 2)))
}

class Borrowed : AbstractMutableMap<String, Int>() {
    private val backing = LinkedHashMap<String, Int>()
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>> get() = backing.entries
    override fun put(key: String, value: Int): Int? = backing.put(key, value)
}

class Letters(private val held: List<String>) : AbstractMutableSet<String>() {
    override val size: Int get() = held.size
    override fun iterator(): MutableIterator<String> = held.toMutableList().iterator()
    override fun add(element: String): Boolean = false
}

fun same(left: Any, right: Any): Boolean = left == right

fun filled(map: MutableMap<String, Int>): Map<String, Int> {
    map["a"] = 1
    map["b"] = 2
    return map
}

fun check(mine: Map<String, Int>, name: String): String? {
    val equal = hashMapOf("b" to 2, "a" to 1)
    val other = hashMapOf("a" to 1, "b" to 3)
    if (!same(equal, mine)) return "$name: map == own"
    if (!same(mine, equal)) return "$name: own == map"
    if (same(other, mine) || same(mine, other)) return "$name: a different value"
    if (same(hashMapOf("a" to 1), mine) || same(mine, hashMapOf("a" to 1))) return "$name: a different size"
    if (!same(equal.entries, mine.entries) || !same(mine.entries, equal.entries)) return "$name: entries"
    if (!same(equal.keys, mine.keys) || !same(mine.keys, equal.keys)) return "$name: keys"
    if (same(emptyMap<String, Int>(), mine) || same(mine, emptyMap<String, Int>())) return "$name: empty"
    val copy = HashMap<String, Int>()
    copy.putAll(mine)
    if (copy != equal) return "$name: putAll: $copy"
    return null
}

fun box(): String {
    check(filled(Table()), "Table")?.let { return "FAIL: $it" }
    check(filled(Borrowed()), "Borrowed")?.let { return "FAIL: $it" }
    check(Fixed(), "Fixed")?.let { return "FAIL: $it" }
    if (!same(setOf("x", "y"), Letters(listOf("y", "x")))) return "FAIL: set == own"
    if (!same(Letters(listOf("y", "x")), setOf("x", "y"))) return "FAIL: own == set"
    if (same(setOf("x", "z"), Letters(listOf("y", "x")))) return "FAIL: different sets"
    if (!same(emptySet<String>(), Letters(listOf()))) return "FAIL: empty set"
    return "OK"
}
