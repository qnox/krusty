OPTIONAL_JVM_INLINE_ANNOTATION
value class Key(val id: Int)

open class Base<K, V>(private val backing: Map<K, V>) : Map<K, V> by backing

class Sub(backing: Map<String, Key>) : Base<String, Key>(backing)

fun box(): String {
    val sub = Sub(mapOf("a" to Key(1)))
    val map: Map<String, Key> = sub
    if (map["a"]?.id != 1 || map["z"] != null) return "fail get"
    if (!map.containsValue(Key(1)) || map.containsValue(Key(2))) return "fail containsValue"
    @Suppress("UNCHECKED_CAST")
    val erased = sub as Map<Any?, Any?>
    if (erased["a"] != Key(1) || erased[3] != null) return "fail erased"
    if (erased.containsValue(4)) return "fail foreign value"
    return "OK"
}
