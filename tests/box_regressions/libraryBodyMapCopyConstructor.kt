// The standard library copies a collection through a constructor of a class the target lays out
// itself inside its own bodies: `Map.plus` and `Map.toMutableMap` through `LinkedHashMap(original)`,
// `Iterable.toMutableSet` through `LinkedHashSet(elements)`. Each constructor delegates to another
// one and then adds the original's contents, so the copy holds them in their iteration order and
// owns its storage.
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
    val members = setOf("y", "x")
    val membersCopy = members.toMutableSet()
    membersCopy.add("z")
    if (members.size != 2) return "the set copy shares storage: $members"
    if (membersCopy.toList() != listOf("y", "x", "z")) return "toMutableSet: $membersCopy"
    return "OK"
}
