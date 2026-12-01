// WITH_STDLIB

// The reference's input is the call's own type variable `T`, which the reference does not fix:
// the result `List<Int>` fixes the referenced function's `E = Int`, and `T` is bounded by it
// afterwards. `javaStaticReferenceFixedByResult.kt` is the same rule over Java static methods.
fun <T> accept(reference: (T) -> List<Int>): String = "OK"

fun <T> apply(reference: (T) -> List<Int>, argument: T): List<Int> = reference(argument)

fun <E> single(element: E): List<E> = listOf(element)

fun <E> all(vararg elements: E): List<E> = elements.toList()

fun box(): String {
    if (accept(::single) != "OK") return "Fail: single"
    if (accept(::all) != "OK") return "Fail: all"
    if (apply(::single, 7) != listOf(7)) return "Fail: applied"
    return "OK"
}
