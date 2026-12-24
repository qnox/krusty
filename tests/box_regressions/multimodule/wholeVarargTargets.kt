// MODULE: library
// FILE: Library.kt
package fixtures
fun libraryCount(vararg values: Any?): Int = values.size

// MODULE: main(library)
// FILE: WholeVarargTargets.kt
import fixtures.libraryCount
fun <T, R> applyIt(value: T, f: (T) -> R): R = f(value)
class Counter(vararg values: Any?) { val size = values.size }
fun box(): String {
    val array = arrayOf("a", "b")
    val external = applyIt(array, ::libraryCount)
    val constructor = applyIt(array, ::Counter)
    return if (external == 2 && constructor.size == 2) "OK" else "FAIL"
}
