// An inline function inlined into another inline function that is inlined in turn: kotlinc copies
// the inner body's finished code, where the then branch's jump already goes past the else branch's
// return `nop`. The jump threads through the one `goto` it leads into, not through the outer
// return's.

inline fun <R> pick(v: Int, o: (Int) -> R, p: (Int, Int) -> R): R = if (v == 0) o(v) else p(v, v)

inline fun outer(v: Int) {
    pick(v, { _ -> Unit }, { _, _ -> Unit })
}

fun nested(x: Int): Unit {
    outer(x)
}

fun box(): String {
    nested(0)
    nested(1)
    return "OK"
}
