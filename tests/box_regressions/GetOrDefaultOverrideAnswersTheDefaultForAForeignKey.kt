// TARGET_BACKEND: JVM
// WITH_STDLIB
// FULL_JDK
// PLATFORM-SPECIFIC: `Map.getOrDefault` is a `java.util.Map` method that a Kotlin map overrides
// behind JVM bridges, which answer the default argument for a key of another class.
class Own : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> get() = emptySet()
    override fun getOrDefault(key: String, defaultValue: Int): Int = 2
}

class Delegated(private val map: Map<String, String>) : Map<String, String> by map {
    override fun getOrDefault(key: String, defaultValue: String): String = "own"
}

@JvmInline
value class Id(val value: Int)

class Ids(private val map: Map<String, Id>) : Map<String, Id> by map {
    override fun getOrDefault(key: String, defaultValue: Id): Id = Id(5)
}

class NotNullKey<K : Any> : AbstractMap<K, String>() {
    override val entries: Set<Map.Entry<K, String>> get() = emptySet()
    override fun getOrDefault(key: K, defaultValue: String): String = "own"
}

class NotNullKeyWithIntValue<K : Any> : AbstractMap<K, Int>() {
    override val entries: Set<Map.Entry<K, Int>> get() = emptySet()
    override fun getOrDefault(key: K, defaultValue: Int): Int = 4
}

@Suppress("UNCHECKED_CAST")
private fun erased(map: Map<*, *>) = map as java.util.Map<Any?, Any?>

fun box(): String {
    val own = erased(Own())
    if (own.getOrDefault("k", 7) != 2) return "own key: ${own.getOrDefault("k", 7)}"
    if (own.getOrDefault(1, 7) != 7) return "foreign key: ${own.getOrDefault(1, 7)}"
    if (own.getOrDefault(null, 7) != 7) return "null key: ${own.getOrDefault(null, 7)}"

    val delegated = erased(Delegated(emptyMap()))
    if (delegated.getOrDefault("k", "d") != "own") return "delegated own key"
    if (delegated.getOrDefault(1, "d") != "d") return "delegated foreign key"
    if (Delegated(emptyMap()).getOrDefault("k", "d") != "own") return "delegated direct call"

    if (Ids(emptyMap()).getOrDefault("k", Id(9)) != Id(5)) return "value class own key"
    val ids = erased(Ids(emptyMap()))
    if (ids.getOrDefault(1, "kept") != "kept") return "value class foreign key"

    val notNull = erased(NotNullKey<String>())
    if (notNull.getOrDefault(null, "d") != "d") return "null to a not-null key"
    if (notNull.getOrDefault("k", "d") != "own") return "not-null key"

    val primitive = erased(NotNullKeyWithIntValue<String>())
    if (primitive.getOrDefault(null, 3) != 3) return "null key with Int value"
    if (primitive.getOrDefault("k", 3) != 4) return "key with Int value"
    return "OK"
}
