class CountedText(private val value: String) : CharSequence {
    var indexedReads = 0

    override val length: Int get() = value.length

    override fun get(index: Int): Char {
        indexedReads++
        return value[index]
    }

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        value.subSequence(startIndex, endIndex)
}

fun collect(text: CharSequence): String {
    var result = ""
    for (entry in text.withIndex()) {
        result += "${entry.index}:${entry.value};"
    }
    return result
}

fun box(): String {
    val expected = "0:O;1:K;"
    if (collect("OK") != expected) return "string"
    if (collect(StringBuilder().append("OK")) != expected) return "builder"
    val custom = CountedText("OK")
    if (collect(custom) != expected || custom.indexedReads != 2) return "program"
    return "OK"
}
