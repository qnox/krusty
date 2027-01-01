// TARGET_BACKEND: JVM
// `Names<K>` fixes the value type of `HashMap`, so its own view of `get` already returns `String`.
// A subclass that binds `K` adds the `String get(Object)` bridge and no `Object get(Object)` beside
// it.
open class Names<K> : java.util.HashMap<K, String>()

class Numbered : Names<Int>()

open class Layer<K> : Names<K>()

class Layered : Layer<Int>()

fun box(): String {
    val numbered = Numbered()
    numbered[1] = "one"
    numbered[2] = "two"
    val erased: Any = numbered
    val view = erased as Map<Any, Any>
    if (view[1] != "one" || view["1"] != null) return "get"
    if (numbered.getOrDefault(3, "three") != "three") return "getOrDefault"
    if (numbered.remove(2) != "two") return "remove"
    val layered = Layered()
    layered[4] = "four"
    return if (layered[4] == "four" && numbered.size == 1) "OK" else "size"
}
