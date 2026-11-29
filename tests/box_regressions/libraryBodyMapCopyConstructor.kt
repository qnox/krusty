// The standard library copies a map through `LinkedHashMap(original)` inside its own bodies:
// `Map.plus` and `Map.toMutableMap`. That constructor delegates to another one and then runs
// `putAll(original)`, so the copy holds the original's entries in its iteration order and owns
// its storage.
fun box(): String {
    var map: Map<String, Int> = mapOf("a" to 1)
    map += "b" to 2
    if (map.keys.toList() != listOf("a", "b")) return "plus pair: $map"
    val merged = map + mapOf("c" to 3, "a" to 4)
    if (merged.toList() != listOf("a" to 4, "b" to 2, "c" to 3)) return "plus map: $merged"
    val copy = map.toMutableMap()
    copy["d"] = 5
    if (map.size != 2) return "the copy shares storage: $map"
    if (copy.keys.toList() != listOf("a", "b", "d")) return "toMutableMap: $copy"
    return "OK"
}
