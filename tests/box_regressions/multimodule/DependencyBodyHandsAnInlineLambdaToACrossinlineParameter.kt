// A dependency body hands an inline lambda parameter on to another inline function's crossinline
// parameter, which that function keeps in a comparator it returns. The lambda is then a value of
// the outer call too. On Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
inline fun <T> byDescending(crossinline key: (T) -> Int): Comparator<T> =
    Comparator { a, b -> key(b) - key(a) }

inline fun <T> comparatorOf(crossinline key: (T) -> Int): Comparator<T> = byDescending(key)

fun ordered(): String = listOf(3, 1, 2).sortedWith(comparatorOf<Int> { it }).joinToString()

fun orderedByStdlib(): String = listOf(3, 1, 2).sortedByDescending { it }.joinToString()

// MODULE: main(lib)
fun box(): String {
    val own = ordered()
    if (own != "3, 2, 1") return "FAIL own $own"
    val library = orderedByStdlib()
    return if (library == "3, 2, 1") "OK" else "FAIL library $library"
}
