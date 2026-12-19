OPTIONAL_JVM_INLINE_ANNOTATION
value class Key(val id: Int)

open class Base<K, V>(private val backing: Map<K, V>) : Map<K, V> by backing

class KeyBased(backing: Map<Key, String>) : Base<Key, String>(backing)

fun box(): String {
    val m = KeyBased(mapOf(Key(1) to "O"))
    if (!m.containsKey(Key(1)) || m.containsKey(Key(2))) return "fail containsKey"
    if (m[Key(1)] != "O" || m[Key(2)] != null) return "fail get"
    if (m.getOrDefault(Key(2), "K") != "K") return "fail getOrDefault"
    @Suppress("UNCHECKED_CAST")
    val erased = m as Map<Any?, String>
    if (erased.containsKey(1) || erased[1] != null) return "fail erased"
    return "OK"
}
