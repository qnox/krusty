// `setValue` on an entry of a map writes through to the map and answers the value that was there,
// whether the entry is read through its own type or beside an entry a program class implements.
class Held(override val key: String, private var held: String) : MutableMap.MutableEntry<String, String> {
    override val value: String get() = held
    override fun setValue(newValue: String): String {
        val old = held
        held = newValue
        return old
    }
}

fun replace(entry: MutableMap.MutableEntry<String, String>, value: String): String =
    entry.setValue(value)

fun box(): String {
    val map = linkedMapOf("a" to "1", "b" to "2")
    for (entry in map) {
        val old = entry.setValue(entry.value + "!")
        if (old + "!" != entry.value) return "FAIL: old $old"
    }
    if (map.toString() != "{a=1!, b=2!}") return "FAIL: written $map"
    val first = map.entries.first()
    if (replace(first, "x") != "1!") return "FAIL: through the interface"
    if (map["a"] != "x") return "FAIL: not written through $map"
    val own = Held("c", "3")
    if (replace(own, "y") != "3" || own.value != "y") return "FAIL: own entry"
    return "OK"
}
