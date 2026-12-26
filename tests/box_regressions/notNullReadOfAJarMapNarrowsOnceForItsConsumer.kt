// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: reads a java.util.concurrent.ConcurrentHashMap.
// `map[k]!! += x` null-checks the map's Object result and narrows it once, to the collection
// the plusAssign takes, not to the list first.
import java.util.concurrent.ConcurrentHashMap

class Registry {
    private val identities = ConcurrentHashMap<String, MutableList<String>>()

    fun reset(key: String) {
        identities[key] = mutableListOf()
    }

    fun add(key: String, value: String) {
        identities[key]!! += value
    }

    fun list(key: String): List<String> = identities[key]?.toList() ?: emptyList()
}

fun box(): String {
    val registry = Registry()
    registry.reset("k")
    registry.add("k", "x")
    registry.add("k", "y")
    if (registry.list("k") != listOf("x", "y")) return "list"
    try {
        registry.add("missing", "z")
        return "no NPE"
    } catch (_: NullPointerException) {
    }
    return "OK"
}
