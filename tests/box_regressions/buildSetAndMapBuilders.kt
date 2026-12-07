// WITH_STDLIB
// `buildSet` and `buildMap` fill the builder their block receives and answer it: duplicates
// collapse, a later `put` replaces an earlier one, and the capacity hint changes nothing.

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
    return "OK"
}
