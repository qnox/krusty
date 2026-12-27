// WITH_STDLIB
// MODULE: lib
// FILE: Lib.kt
interface Sink {
    class Item(val name: String)
    fun add(label: String, vararg items: Item): String
    fun words(vararg words: String): String
    fun <T> pick(vararg values: T): T
}

// MODULE: main(lib)
// FILE: main.kt
class Collector : Sink {
    override fun add(label: String, vararg items: Sink.Item): String = label + items.joinToString("") { it.name }
    override fun words(vararg words: String): String = words.joinToString("+")
    override fun <T> pick(vararg values: T): T = values[0]
}

fun box(): String {
    val sink: Sink = Collector()
    if (sink.add("a", Sink.Item("b"), Sink.Item("c")) != "abc") return "add"
    if (sink.words("x", "y") != "x+y") return "words"
    if (sink.pick("p", "q") != "p") return "pick"
    return "OK"
}
