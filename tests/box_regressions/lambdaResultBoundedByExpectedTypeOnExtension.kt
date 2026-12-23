// The call's expected type bounds a result variable no argument has solved on an extension call
// too: the lambda's own result decides it (`Q`), so the inlined lambda return is not cast to the
// expected element type (`P`), as kotlinc emits.
open class P
class Q : P()

fun mkq(): Q = Q()

inline fun <R> Map<String, Int>.mv(t: () -> R): Map<String, R> = mapValues { t() }

fun b(s: Map<String, Int>): Map<String, P> = s.mv { mkq() }

fun box(): String {
    val m = b(mapOf("a" to 1))
    return if (m["a"] is Q) "OK" else "bad"
}
