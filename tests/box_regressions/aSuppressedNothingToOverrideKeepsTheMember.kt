// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// TARGET_BACKEND: JVM
// WITH_STDLIB

import java.util.function.BiFunction

class Shadow<K, V>(private val origin: MutableMap<K, V>) : MutableMap<K, V> by origin {
    @Suppress("NOTHING_TO_OVERRIDE")
    override fun computeIfPresent(key: K, remappingFunction: BiFunction<in K, in V, out V?>): V? = null

    @Suppress("NOTHING_TO_OVERRIDE")
    override fun merge(key: K, value: V, remappingFunction: BiFunction<in V, in V, out V?>): V? = value
}

// A method the JDK adds to the built-in map takes no `override`.
class Plain<K, V>(private val origin: MutableMap<K, V>) : MutableMap<K, V> by origin {
    fun merge(key: K, value: V, remappingFunction: BiFunction<in V, in V, out V?>): V? = value
}

fun box(): String {
    val shadow: MutableMap<String, String> = Shadow(mutableMapOf("a" to "b"))
    if (shadow.computeIfPresent("a") { _, v -> v } != null) return "computeIfPresent"
    val plain: MutableMap<String, String> = Plain(mutableMapOf("a" to "K"))
    return shadow.merge("a", "O") { x, y -> x + y }!! + plain.merge("a", "K") { x, y -> x + y }!!
}
