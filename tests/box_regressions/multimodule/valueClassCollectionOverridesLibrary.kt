// MODULE: lib
// FILE: Lib.kt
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

class DirectDMap(private val backing: Map<Key, String>) : Map<Key, String> by backing

open class GenericDMap<K, V>(private val backing: Map<K, V>) : Map<K, V> by backing

// MODULE: main(lib)
// FILE: Main.kt
fun callLibrary(
    km: OverrideKeyMap,
    vm: OverrideValMap,
    sm: OverrideStrMap,
    dm: DirectDMap,
    gm: GenericDMap<Key, String>,
): String {
    if (km[Key(1)] != "O" || km[Key(9)] != null) return "fail km"
    if (!km.containsKey(Key(1)) || km.containsKey(Key(9))) return "fail km.containsKey"
    if (vm["k"] != Val("V") || vm["missing"] != null) return "fail vm"
    if ((sm["k"] ?: "") != "K" || !sm.containsKey("k") || sm.containsKey("missing")) return "fail sm"
    if (dm[Key(1)] != "O" || dm[Key(9)] != null) return "fail dm"
    if (gm[Key(1)] != "O" || gm[Key(9)] != null) return "fail gm"
    return "OK"
}

fun box(): String = callLibrary(
    OverrideKeyMap(mapOf(Key(1) to "O")),
    OverrideValMap(mapOf("k" to Val("V"))),
    OverrideStrMap(mapOf("k" to "K")),
    DirectDMap(mapOf(Key(1) to "O")),
    GenericDMap(mapOf(Key(1) to "O")),
)
