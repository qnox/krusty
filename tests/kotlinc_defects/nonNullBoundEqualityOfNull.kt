// A type parameter whose bounds are non-nullable is a non-nullable `==` operand too: kotlinc-native
// asks the left operand for its `equals` without a test, and a `null` an unchecked cast let into
// the type dies of SIGSEGV. The JVM compares it safely.
class In<in K>
fun <E> intersect(vararg x: In<E>): E = null as E
fun <T : Any> same(a: T, b: T) = a == b

fun box(): String {
    val a = intersect(In<Int>(), In<String>())
    return if (same(a, a)) "OK" else "NOT_OK"
}
