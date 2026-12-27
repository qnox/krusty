class Entry(private val entry: Map.Entry<String, Int>) : Map.Entry<String, Int> by entry

class Pair2(override val key: String, override val value: Int) : Map.Entry<String, Int>

class Wrapped(private val entry: Map.Entry<String, Int>) : Map.Entry<String, Int> by entry

fun box(): String {
    val entry: Map.Entry<String, Int> = Entry(mapOf("k" to 3).entries.first())
    if (entry.key != "k" || entry.value != 3) return "Fail entry"
    val direct = Wrapped(Pair2("a", 7))
    if (direct.key != "a" || direct.value != 7) return "Fail program delegate ${direct.value}"
    return "OK"
}
