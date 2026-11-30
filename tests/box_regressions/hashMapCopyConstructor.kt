// `HashMap(original)` and `LinkedHashMap(original)` copy any map: the copy owns its storage, and a
// linked copy keeps the order the entries were walked in.
fun box(): String {
    val source = linkedMapOf("b" to 2, "a" to 1, "c" to 3)
    val map = HashMap(source)
    if (map.size != 3 || map["a"] != 1 || map["b"] != 2 || map["c"] != 3) return "Fail contents: $map"

    val copy = HashMap(map)
    copy["d"] = 4
    if (map.size != 3 || copy.size != 4) return "Fail independent: ${map.size} ${copy.size}"

    val linked = LinkedHashMap(source)
    var order = ""
    for (key in linked.keys) order += key
    if (order != "bac") return "Fail order: $order"

    val empty = HashMap(emptyMap<String, Int>())
    if (!empty.isEmpty()) return "Fail empty"
    empty["x"] = 1
    if (empty.size != 1) return "Fail grow"
    return "OK"
}
