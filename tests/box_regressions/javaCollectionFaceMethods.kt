// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util.Map` and `java.util.Collection`, spelled as Java types, keep the
// methods those JDK interfaces declare. Kotlin's `size`, `keys`, `values`, and `entries`
// properties belong to the classes that inherit them, and to `kotlin.collections`.

fun box(): String {
    val map = java.util.HashMap<String, String>() as java.util.Map<String, String>
    if (map.size() != 0) return "map size ${map.size()}"
    if (!map.values().isEmpty()) return "map values"
    if (map.keySet().size != 0) return "map keys"
    if (map.entrySet().size != 0) return "map entries"
    if (!map.isEmpty() || !map.isEmpty) return "map empty"
    val collection = java.util.ArrayList<String>() as java.util.Collection<String>
    if (collection.size() != 0) return "collection size"
    val list = java.util.ArrayList<String>() as java.util.List<String>
    if (list.size != 0) return "list size"
    val set = java.util.HashSet<String>() as java.util.Set<String>
    if (set.size != 0) return "set size"
    val hash = java.util.HashMap<String, String>()
    if (hash.size != 0 || hash.keys.size != 0) return "hash size"
    val kotlinMap: Map<String, String> = emptyMap()
    if (kotlinMap.size != 0 || kotlinMap.keys.size != 0) return "kotlin map"
    val kotlinCollection: Collection<String> = emptyList()
    if (kotlinCollection.size != 0) return "kotlin collection"
    return "OK"
}
