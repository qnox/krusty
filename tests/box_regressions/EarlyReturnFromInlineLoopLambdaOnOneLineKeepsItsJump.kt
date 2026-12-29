// A labeled return out of a lambda that a nested inline loop runs on one line keeps kotlinc's
// `nop; goto`, so the conditional jump in front of it is not negated.
inline fun loopUntil(action: (Int) -> Unit): Nothing {
    var round = 0
    while (true) action(round++)
}

inline fun <R> plain(block: (Int) -> R): R = block(1)

var count = 0

fun f() {
    plain s@{ i -> loopUntil { r -> if (r == 2) return@s } }
    count++
}

fun box(): String {
    f()
    return if (count == 1) "OK" else "Fail: $count"
}
