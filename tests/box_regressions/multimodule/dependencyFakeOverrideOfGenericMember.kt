// MODULE: library
// FILE: Library.kt
package fixture

abstract class Runner<T> {
    private var finished: T? = null

    // The member has a type parameter of its own, which a fake override's id numbers after the
    // class's.
    fun <R> run(receiver: R, block: (R) -> T): T {
        val result = block(receiver)
        finished = result
        return result
    }
}

// A class private to its file inherits the member, so the call is of a file-local fake override.
private class Counter : Runner<Int>() {
    fun count(): Int = run("abc") { it.length }
}

fun count(): Int = Counter().count()

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val result = count()
    return if (result == 3) "OK" else "count is $result"
}
