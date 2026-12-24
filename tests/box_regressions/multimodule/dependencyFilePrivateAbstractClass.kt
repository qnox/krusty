// MODULE: library
// FILE: Library.kt
package fixture

// A library class reads through a base class that is private to its file and abstract: the base
// keeps a constructor property and an abstract member, and each subclass private to the file
// implements the member. kotlinc names the property accessor a subclass inherits by the identity
// it would have in a public class, scoped to the file, and no declaration of the library defines it.
private abstract class Window<T>(val items: List<T>) {
    val size: Int get() = items.size
    abstract fun describe(): String
}

private class Prefix<T>(items: List<T>) : Window<T>(items) {
    override fun describe(): String = "prefix of " + size
}

private class Suffix<T>(items: List<T>) : Window<T>(items) {
    override fun describe(): String = "suffix of " + items.size
}

class Windows<T>(private val items: List<T>) {
    val first: Int get() = Prefix(items).size
    fun prefix(): String = Prefix(items).describe()
    fun suffix(): String = Suffix(items).describe()
}

// MODULE: main(library)
// FILE: main.kt
package fixture

fun box(): String {
    val windows = Windows(listOf(1, 2, 3))
    if (windows.first != 3) return "FAIL first ${windows.first}"
    if (windows.prefix() != "prefix of 3") return "FAIL prefix ${windows.prefix()}"
    if (windows.suffix() != "suffix of 3") return "FAIL suffix ${windows.suffix()}"
    return "OK"
}
