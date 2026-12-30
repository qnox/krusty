// A reference to a `vararg` function passed where the enclosing call declares the function's input
// as a type variable that another argument fixes to a non-array type (an integer literal here)
// collects that input as one element; the whole-array placement is not available to it.
fun <T, R> ap(t: T, f: (T) -> R): R = f(t)

fun <T> apCount(t: T, f: (T) -> Int): Int = f(t)

fun <A, T, R> tw(a: A, t: T, f: (A, T) -> R): R = f(a, t)

fun va(vararg x: Int) = x.size

fun vs(vararg x: String) = x.size

fun vl(vararg x: Long) = x.sum()

class K {
    fun m(vararg x: Int) = x.sum()
}

object O {
    fun o(vararg x: Int) = x.size
}

fun box(): String {
    if (ap(1, ::va) != 1) return "ap"
    if (apCount(1, ::va) != 1) return "apCount"
    if (ap("s", ::vs) != 1) return "string"
    if (ap(5L, ::vl) != 5L) return "long"
    val one = 1
    if (ap(one, ::va) != 1) return "variable"
    if (ap<Int, Int>(1, ::va) != 1) return "explicit"
    if (ap(5, K()::m) != 5) return "bound member"
    if (ap(one, K()::m) != 1) return "bound member variable"
    if (ap(5, O::o) != 1) return "object member"
    if (tw(K(), 5, K::m) != 5) return "unbound member"
    return "OK"
}
