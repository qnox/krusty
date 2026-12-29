// A library class overrides an interface property with a delegated property and is subclassed by
// the program: the getter the library exports for its consumer calls through the class's own table.
// MODULE: lib
interface Named {
    val size: Int
}

open class Lazily(private val name: String) : Named {
    override val size: Int by lazy { name.length }
}

// MODULE: main(lib)
class Plain : Lazily("abcdef")

class Own : Lazily("a") {
    override val size: Int get() = 42
}

fun box(): String {
    if (Plain().size != 6) return "plain: ${Plain().size}"
    val own: Lazily = Own()
    if (own.size != 42) return "own: ${own.size}"
    val named: Named = own
    if (named.size != 42) return "named: ${named.size}"
    if ((Plain() as Named).size != 6) return "plain via interface: ${(Plain() as Named).size}"
    return "OK"
}
