// An inline function inlined into another inline function that is inlined in turn: kotlinc copies
// the inner function's method node, whose jump target for the then branch stands behind the
// closing line number of the frame, so the jump lands past the frame's closing `nop`.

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
