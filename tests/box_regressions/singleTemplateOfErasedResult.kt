interface Element

class Entry(val text: String) : Element {
    override fun toString() = text
}

class Table(private val content: Map<String, Element>) : Element, Map<String, Element> by content

fun single(table: Table, key: String) = "${table[key]}"

fun explicit(table: Table, key: String) = table[key].toString()

fun joined(table: Table, key: String) = "${table[key]}:${table[key]}"

fun box(): String {
    val table = Table(mapOf("a" to Entry("one")))
    if (single(table, "a") != "one") return "Fail single hit"
    if (single(table, "b") != "null") return "Fail single miss"
    if (explicit(table, "a") != "one") return "Fail explicit"
    if (joined(table, "a") != "one:one") return "Fail joined"
    return "OK"
}
