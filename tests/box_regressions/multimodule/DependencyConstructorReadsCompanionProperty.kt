// A library constructor delegates with an argument read from a property of its class's companion,
// and source code only calls a library function that constructs it.
// MODULE: lib
class PhaseContent(val relation: String, val items: MutableList<String>) {
    constructor(relation: String) : this(relation, Shared)

    companion object {
        private val Shared: MutableList<String> = ArrayList()
    }
}

fun contentSize(relation: String): Int = PhaseContent(relation).items.size

// MODULE: main(lib)
fun box(): String {
    val size = contentSize("last")
    return if (size == 0) "OK" else size.toString()
}
