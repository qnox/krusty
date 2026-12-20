open class Base<K, V>(private val backing: Map<K, V>) : Map<K, V> by backing

class StringKeyed(backing: Map<String, Int>) : Base<String, Int>(backing)

fun box(): String {
    val m = StringKeyed(mapOf("a" to 1))
    if (!m.containsKey("a") || m.containsKey("b")) return "fail containsKey"
    if (!m.containsValue(1) || m.containsValue(2)) return "fail containsValue"
    if (m["a"] != 1 || m["b"] != null) return "fail get"
    @Suppress("UNCHECKED_CAST")
    val erased = m as Map<Any?, Any?>
    if (erased.containsKey(1) || erased[1] != null) return "fail erased"
    return "OK"
}
