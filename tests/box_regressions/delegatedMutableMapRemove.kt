class Storage : MutableMap<String, Any?> by HashMap()

fun box(): String {
    val storage = Storage()
    storage.put("a", 1)
    storage.put("b", "x")
    if (storage.size != 2) return "size: ${storage.size}"
    if (storage.remove("a") != 1) return "remove present"
    if (storage.remove("a") != null) return "remove absent"
    if (storage.containsKey("a")) return "still there"
    if (storage["b"] != "x") return "other lost"
    val view: Map<String, Any?> = storage
    if (view.entries.single().key != "b") return "entries via Map"
    if (view.keys.single() != "b" || view.values.single() != "x") return "keys or values via Map"
    val map: MutableMap<String, Any?> = storage
    if (map.remove("b") != "x") return "remove via interface"
    if (!map.isEmpty()) return "not empty"
    return "OK"
}
