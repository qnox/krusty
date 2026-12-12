fun <T> applyIt(t: T, f: (T) -> Int): Int = f(t)
class Counter<E> { fun count(vararg values: E): Int = values.size }

fun box(): String {
    val array = arrayOf("a", "b")
    val concrete = applyIt(array, Counter<String>()::count)
    val broad = applyIt(array, Counter<Any?>()::count)
    return if (concrete == 2 && broad == 2) "OK" else "FAIL"
}
