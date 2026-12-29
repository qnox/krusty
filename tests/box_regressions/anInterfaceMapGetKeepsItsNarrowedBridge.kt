// TARGET_BACKEND: JVM
// An interface that overrides `Map.get` at a narrower result writes two bridges for it: the erased
// `Object get(Object)` and one at its own result, as a class does.
interface Scores : Map<String, Int> {
    override val size: Int get() = 1
    override val entries: Set<Map.Entry<String, Int>> get() = mapOf("a" to 1).entries
    override val keys: Set<String> get() = setOf("a")
    override val values: Collection<Int> get() = listOf(1)
    override fun isEmpty(): Boolean = false
    override fun containsKey(key: String): Boolean = key == "a"
    override fun containsValue(value: Int): Boolean = value == 1
    override fun get(key: String): Int? = if (key == "a") 1 else null
}

class Table : Scores

fun box(): String {
    val erased: Any = Table()
    val view = erased as Map<Any, Any>
    if (view["a"] != 1) return "get"
    if (view[2] != null) return "other key"
    return if (Table()["b"] == null) "OK" else "missing"
}
