// A library function's body copies a collection through the constructor of a class the target
// lays out itself (`toMutableMap` is `LinkedHashMap(this)`, `toMutableSet` is `LinkedHashSet(this)`),
// so the copy runs the stdlib constructor body instead of a construction the call site chose.
fun box(): String {
    val original = mapOf("a" to 1, "b" to 2)
    val copy = original.toMutableMap()
    copy["c"] = 3
    if (original.size != 2) return "Fail original: $original"
    if (copy != mapOf("a" to 1, "b" to 2, "c" to 3)) return "Fail copy: $copy"
    val members = setOf("x", "y")
    val membersCopy = members.toMutableSet()
    membersCopy.add("z")
    if (members.size != 2) return "Fail members: $members"
    if (membersCopy != setOf("x", "y", "z")) return "Fail members copy: $membersCopy"
    return "OK"
}
