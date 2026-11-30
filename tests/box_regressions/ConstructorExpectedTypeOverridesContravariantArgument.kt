interface Strategy<in K> {
    fun hash(value: K): Int
}

open class CustomMap<K, V>(private val strategy: Strategy<in K>) {
    private val entries = LinkedHashMap<Int, V>()

    fun put(key: K, value: V) {
        entries[strategy.hash(key)] = value
    }

    fun size(): Int = entries.size
}

fun <V> createLinkedMap(): CustomMap<String, V> {
    return CustomMap(object : Strategy<String?> {
        override fun hash(value: String?): Int = value?.lowercase().hashCode()
    })
}

fun <V> createFromProperty(strategy: Strategy<String?>): CustomMap<String, V> = CustomMap(strategy)

fun box(): String {
    val map = createLinkedMap<Int>()
    map.put("a", 1)
    map.put("A", 2)
    map.put("b", 3)
    if (map.size() != 2) return "FAIL: ${map.size()}"

    val other = createFromProperty<String>(object : Strategy<String?> {
        override fun hash(value: String?): Int = 0
    })
    other.put("x", "y")
    other.put("z", "w")
    if (other.size() != 1) return "FAIL: ${other.size()}"
    return "OK"
}
