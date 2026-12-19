// WITH_STDLIB
// A source read of an `inline` dependency property is a call of its getter, expanded from the
// getter's template: a getter that reads a `@PublishedApi internal` field, that of an `inline var`,
// and one inherited from a generic base class by a class that fixes its type argument.
// MODULE: lib
// FILE: Library.kt
package fixture

class Cell {
    @PublishedApi
    internal var stored = 0

    fun put(next: Int) {
        stored = next
    }

    inline val doubled: Int
        get() = stored * 2

    inline var value: Int
        get() = stored + 1
        set(next) {
            stored = next
        }
}

open class Base<T>(@PublishedApi internal val item: T) {
    inline val held: T
        get() = item
}

class Derived(item: String) : Base<String>(item)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val cell = Cell()
    cell.put(4)
    if (cell.doubled != 8) return "fail doubled: ${cell.doubled}"
    if (cell.value != 5) return "fail value: ${cell.value}"
    val derived = Derived("kotlin")
    if (derived.held.length != 6) return "fail held: ${derived.held}"
    return "OK"
}
