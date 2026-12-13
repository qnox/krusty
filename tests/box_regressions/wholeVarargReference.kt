fun <T> applyIt(t: T, f: (T) -> Int): Int = f(t)
fun count(vararg values: Any?): Int = values.size
fun <E> countGeneric(vararg values: E): Int = values.size

fun box(): String {
    val array = arrayOf("a", "b")
    val concrete = applyIt(array, ::count)
    val generic = applyIt(array, ::countGeneric)
    return if (concrete == 2 && generic in 1..2) "OK" else "FAIL"
}
