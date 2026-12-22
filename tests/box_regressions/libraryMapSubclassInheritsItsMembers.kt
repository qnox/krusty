class One : Map.Entry<String, Int> {
    override val key: String = "one"
    override val value: Int = 1
}

class Pairs : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> = setOf(One())
}

class MorePairs : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> = setOf(One())
}

open class Middle : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> = setOf(One())
}

class Bottom : Middle()

class Store : AbstractMutableMap<String, Int>() {
    private val data = LinkedHashMap<String, Int>()
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>>
        get() = data.entries

    override fun put(key: String, value: Int): Int? = data.put(key, value)
}

class Direct : Map<String, Int> {
    override val size: Int = 1
    override fun isEmpty(): Boolean = false
    override fun containsKey(key: String): Boolean = key == "one"
    override fun containsValue(value: Int): Boolean = value == 1
    override fun get(key: String): Int? = if (key == "one") 1 else null
    override val keys: Set<String> = setOf("one")
    override val values: Collection<Int> = listOf(1)
    override val entries: Set<Map.Entry<String, Int>> = setOf(One())
}

fun checkLookups(map: Map<String, Int>, label: String): String? {
    if (map["one"] != 1 || map["two"] != null) return "$label get"
    if (!map.containsKey("one") || map.containsKey("two")) return "$label containsKey"
    if (!map.containsValue(1) || map.containsValue(2)) return "$label containsValue"
    if (map.size != 1 || map.isEmpty()) return "$label size"
    return null
}

fun check(map: Map<String, Int>, label: String): String? {
    checkLookups(map, label)?.let { return it }
    if (map.keys != setOf("one") || map.values.toList() != listOf(1)) return "$label keys/values"
    return null
}

fun box(): String {
    check(Pairs(), "Pairs")?.let { return it }
    check(MorePairs(), "MorePairs")?.let { return it }
    check(Bottom(), "Bottom")?.let { return it }
    val store = Store()
    store["one"] = 1
    checkLookups(store, "Store")?.let { return it }
    check(Direct(), "Direct")?.let { return it }
    var walked = 0
    for ((key, value) in Pairs()) {
        if (key != "one" || value != 1) return "Pairs entry $key=$value"
        walked++
    }
    if (walked != 1) return "Pairs walked $walked"
    if (Pairs() != mapOf("one" to 1)) return "Pairs equals"
    if (Pairs().toString() != "{one=1}") return "Pairs toString ${Pairs()}"
    val runtime = mapOf("one" to 1)
    check(runtime, "runtime")?.let { return it }
    return "OK"
}
