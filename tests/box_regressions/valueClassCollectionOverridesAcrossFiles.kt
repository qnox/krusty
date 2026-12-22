// FILE: Defs.kt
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

// FILE: Call.kt
fun callSibling(km: OverrideKeyMap, vm: OverrideValMap, sm: OverrideStrMap): String {
    val a = km[Key(1)] ?: return "fail km"
    val b = vm["k"] ?: return "fail vm"
    val c = sm["k"] ?: return "fail sm"
    return if (a == "O" && b == Val("V") && c == "K") "OK" else "fail cmp"
}

fun box(): String = callSibling(
    OverrideKeyMap(mapOf(Key(1) to "O")),
    OverrideValMap(mapOf("k" to Val("V"))),
    OverrideStrMap(mapOf("k" to "K")),
)
