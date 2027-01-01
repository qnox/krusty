// A smart cast adds a type to the declared one: after the cast, `strings` is still an
// `ArrayList<String>` wherever it is read for its elements.

interface Source<out T> {
    fun value(): T
}

interface Cell<T> : Source<T> {
    fun put(value: T)
}

class Slot<T>(private var held: T) : Cell<T> {
    override fun value(): T = held

    override fun put(value: T) {
        held = value
    }
}

fun <T> Source<T>.read(): T = value()

@Suppress("UNCHECKED_CAST")
fun cast(): ArrayList<String> {
    val strings = arrayListOf("O", "K")
    (strings as MutableList<Any>).add(5)
    return strings
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val iterated = arrayListOf("O", "K")
    (iterated as MutableList<Any>).add("!")
    var loop = ""
    for (element in iterated) {
        val text: String = element
        loop += text
    }
    if (loop != "OK!") return "for: $loop"

    val destructured = arrayListOf("O", "K")
    (destructured as MutableList<Any>).add(5)
    val (first, second) = destructured
    val head: String = first
    val next: String = second
    if (head + next != "OK") return "destructured: $head$next"

    val visited = arrayListOf("O", "K")
    (visited as MutableList<Any>).add("!")
    var each = ""
    visited.forEach {
        val text: String = it
        each += text
    }
    if (each != "OK!") return "forEach: $each"

    val slot = Slot("OK")
    (slot as Cell<Any>).put("OK")
    val held: String = slot.read()
    if (held != "OK") return "slot: $held"

    val read = cast()
    val got: String = read.get(0)
    val indexed: String = read[1]
    return got + indexed
}
