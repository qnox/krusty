// A type variable that only incompatible upper bounds constrain is their intersection, which no
// value inhabits, and `null as E` still produces one. The JVM compares two of them safely with
// `==`; kotlinc-native asks the non-nullable left operand for its `equals` without a test and
// dies of SIGSEGV.
class In<in K>
fun <E> intersect(vararg x: In<E>): E = null as E

fun box(): String {
    val a = intersect(In<Int>(), In<String>())
    val b = intersect(In<Int>(), *arrayOf(In<String>()))
    return if (a == null && a == b) "OK" else "NOT_OK"
}
