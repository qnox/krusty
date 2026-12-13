// WITH_STDLIB
// `buildSet` and `buildMap` fill the builder their block receives and answer it: duplicates
// collapse, a later `put` replaces an earlier one, and the capacity hint changes nothing. What they
// answer is read-only: every member that writes throws `UnsupportedOperationException`, even one
// that would change nothing.

fun rejects(write: () -> Unit): Boolean =
    try {
        write()
        false
    } catch (e: UnsupportedOperationException) {
        true
    }

fun box(): String {
    val set = buildSet {
        add("a")
        add("b")
        add("a")
    }
    if (set.size != 2 || !set.contains("a") || !set.contains("b")) return "fail set: " + set
    val sized = buildSet(4) { add(1); add(2) }
    if (sized.size != 2 || !sized.contains(2)) return "fail sized: " + sized
    if (buildSet<Int> { }.size != 0) return "fail empty set"
    val map = buildMap {
        put("a", 1)
        put("b", 2)
        put("a", 3)
    }
    if (map.size != 2 || map["a"] != 3 || map["b"] != 2) return "fail map: " + map
    if (buildMap<String, Int> { }.size != 0) return "fail empty map"
    val writableSet = set as MutableSet<String>
    if (!rejects { writableSet.add("c") }) return "fail set add"
    if (!rejects { writableSet.add("a") }) return "fail set add present"
    if (!rejects { writableSet.remove("a") }) return "fail set remove"
    if (!rejects { writableSet.addAll(listOf<String>()) }) return "fail set addAll"
    if (!rejects { writableSet.clear() }) return "fail set clear"
    val writableMap = map as MutableMap<String, Int>
    if (!rejects { writableMap.put("c", 4) }) return "fail map put"
    if (!rejects { writableMap.remove("z") }) return "fail map remove"
    if (!rejects { writableMap.putAll(mapOf<String, Int>()) }) return "fail map putAll"
    if (!rejects { writableMap.clear() }) return "fail map clear"
    if (set.size != 2 || map.size != 2 || map["a"] != 3) return "fail kept: " + set + map
    return "OK"
}
