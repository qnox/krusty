// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineMap<T>(val map: MutableMap<T, T>) : MutableMap<T, T> by map

fun box(): String {
    val inlineMap = InlineMap(mutableMapOf("a" to "b")).also { it.putAll(mapOf("b" to "c", "c" to "d")) }
    if (inlineMap.map != mapOf("a" to "b", "b" to "c", "c" to "d")) return "Fail 1"
    return "OK"
}
