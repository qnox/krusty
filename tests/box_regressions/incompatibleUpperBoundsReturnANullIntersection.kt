// FIX_KOTLINC_DEFECTS: NativeEqualityReceiverIsNotChecked
// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
// kotlinc-native asks the non-nullable `a` for its `equals` in `a == b` without a test, so the
// `null` it holds dies of SIGSEGV; the key gives the JVM's null-safe comparison.
class In<in K>
fun <E> intersect(vararg x: In<E>): E = null as E
fun witness(n: Int, s: String) { }
fun check() {
    val a = intersect(In<Int>(), In<String>())
    witness(a, a)
}
fun box(): String {
    val a = intersect(In<Int>(), In<String>())
    val b = intersect(In<Int>(), *arrayOf(In<String>()))
    val c = intersect(x = arrayOf(In<Int>(), In<String>()))
    val d = intersect(x = *arrayOf(In<Int>(), In<String>()))
    val e = intersect(In<Int>(), *arrayOf(In<String>()), In<Long>())
    val f = intersect(*arrayOf(In<Int>()), In<String>(), *arrayOf(In<Long>()))
    return if (a == null && a == b && b == c && c == d && d == e && e == f) "OK" else "NOT_OK"
}
