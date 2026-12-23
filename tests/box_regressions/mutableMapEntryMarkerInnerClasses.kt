class StringEntry(
    override val key: String,
    override var value: String,
) : MutableMap.MutableEntry<String, String> {
    override fun setValue(newValue: String): String {
        val previous = value
        value = newValue
        return previous
    }
}

class GenericEntry<K, V>(
    override val key: K,
    override var value: V,
) : MutableMap.MutableEntry<K, V> {
    override fun setValue(newValue: V): V {
        val previous = value
        value = newValue
        return previous
    }
}

fun box(): String {
    val first = StringEntry("k1", "O")
    val oldFirst = first.setValue("K")
    val second = GenericEntry("k2", 1)
    val oldSecond = second.setValue(2)
    val asEntry: Any = second
    if (first.key != "k1" || oldFirst != "O" || first.value != "K") return "string"
    if (second.key != "k2" || oldSecond != 1 || second.value != 2) return "generic"
    if (asEntry !is MutableMap.MutableEntry<*, *>) return "marker"
    return oldFirst + first.value
}
