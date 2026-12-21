OPTIONAL_JVM_INLINE_ANNOTATION
value class Key(val id: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Val(val s: String)

class OverrideKeyMap(private val backing: Map<Key, String>) : Map<Key, String> {
    override val entries: Set<Map.Entry<Key, String>> get() = backing.entries
    override val keys: Set<Key> get() = backing.keys
    override val size: Int get() = backing.size
    override val values: Collection<String> get() = backing.values
    override fun containsKey(key: Key): Boolean = backing.containsKey(key)
    override fun containsValue(value: String): Boolean = backing.containsValue(value)
    override fun get(key: Key): String? = backing[key]
    override fun isEmpty(): Boolean = backing.isEmpty()
}

class OverrideValMap(private val backing: Map<String, Val>) : Map<String, Val> {
    override val entries: Set<Map.Entry<String, Val>> get() = backing.entries
    override val keys: Set<String> get() = backing.keys
    override val size: Int get() = backing.size
    override val values: Collection<Val> get() = backing.values
    override fun containsKey(key: String): Boolean = backing.containsKey(key)
    override fun containsValue(value: Val): Boolean = backing.containsValue(value)
    override fun get(key: String): Val? = backing[key]
    override fun isEmpty(): Boolean = backing.isEmpty()
}

class OverrideKeyList(private val backing: List<Key>) : List<Key> {
    override val size: Int get() = backing.size
    override fun contains(element: Key): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Key>): Boolean = backing.containsAll(elements)
    override fun get(index: Int): Key = backing[index]
    override fun indexOf(element: Key): Int = backing.indexOf(element)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): Iterator<Key> = backing.iterator()
    override fun lastIndexOf(element: Key): Int = backing.lastIndexOf(element)
    override fun listIterator(): ListIterator<Key> = backing.listIterator()
    override fun listIterator(index: Int): ListIterator<Key> = backing.listIterator(index)
    override fun subList(fromIndex: Int, toIndex: Int): List<Key> = backing.subList(fromIndex, toIndex)
}

class OverrideStrMap(private val backing: Map<String, String>) : Map<String, String> {
    override val entries: Set<Map.Entry<String, String>> get() = backing.entries
    override val keys: Set<String> get() = backing.keys
    override val size: Int get() = backing.size
    override val values: Collection<String> get() = backing.values
    override fun containsKey(key: String): Boolean = backing.containsKey(key)
    override fun containsValue(value: String): Boolean = backing.containsValue(value)
    override fun get(key: String): String? = backing[key]
    override fun isEmpty(): Boolean = backing.isEmpty()
}

fun exercise(
    km: OverrideKeyMap,
    vm: OverrideValMap,
    kl: OverrideKeyList,
    sm: OverrideStrMap,
): String {
    val k1 = Key(1)
    val k2 = Key(2)
    val kMissing = Key(99)
    val v1 = Val("O")
    val vMissing = Val("missing")
    if (km[k1] != "O") return "fail km[k1]"
    if (km[kMissing] != null) return "fail km[kMissing]"
    if (!km.containsKey(k2) || km.containsKey(kMissing)) return "fail km.containsKey"
    if (vm["k"] != v1) return "fail vm[k]"
    if (vm["missing"] != null) return "fail vm[missing]"
    if (!vm.containsValue(v1) || vm.containsValue(vMissing)) return "fail vm.containsValue"
    if (kl[0] != k1 || kl[1] != k2) return "fail kl[i]"
    if (!kl.contains(k1) || kl.contains(kMissing)) return "fail kl.contains"
    if (kl.indexOf(k2) != 1 || kl.lastIndexOf(k1) != 0) return "fail kl.indexOf"
    if ((sm["k"] ?: "") != "K" || !sm.containsKey("k") || sm.containsKey("missing")) return "fail sm"
    return (km[k1] ?: "") + (sm["k"] ?: "")
}

fun box(): String {
    val km = OverrideKeyMap(mapOf(Key(1) to "O", Key(2) to "two"))
    val vm = OverrideValMap(mapOf("k" to Val("O")))
    val kl = OverrideKeyList(listOf(Key(1), Key(2)))
    val sm = OverrideStrMap(mapOf("k" to "K"))
    return exercise(km, vm, kl, sm)
}
