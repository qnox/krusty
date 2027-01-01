// TARGET_BACKEND: JVM
// A generic Kotlin subclass of `HashMap<String, V>` already publishes `get(Object)` and
// `remove(Object)` as final bridges; a subclass that binds `V` adds none of them again.
open class Table<V> : java.util.HashMap<String, V>()

class Counts : Table<Int>()

fun box(): String {
    val counts = Counts()
    counts["a"] = 1
    val erased: Any = counts
    val view = erased as Map<Any, Any>
    if (view["a"] != 1 || view[2] != null) return "get"
    if (counts.getOrDefault("b", 3) != 3) return "getOrDefault"
    if (counts.remove("a") != 1) return "remove"
    return if (counts.size == 0) "OK" else "size"
}
