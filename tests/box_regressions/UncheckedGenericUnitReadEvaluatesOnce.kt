// A read of an erased result as Unit discards the element: the call that produced it still
// evaluates its receiver and index exactly once.

@Suppress("UNCHECKED_CAST")
fun <T> polluted(value: Any?): List<T> = arrayListOf<Any?>(value) as List<T>

var evaluated = 0

fun source(): List<Unit> {
    evaluated++
    return polluted<Unit>(Unit)
}

fun box(): String {
    source()[0]
    return if (evaluated == 1) "OK" else "Unit read evaluated its receiver $evaluated times"
}
