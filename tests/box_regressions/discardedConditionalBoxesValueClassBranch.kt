// A conditional statement with an `else` is coerced to `Unit` in each branch where the branch is
// produced, so a branch ending in a value class (a plain call, an inline call that returns its
// receiver, or a `Result` chain) is boxed with `box-impl` before it is dropped. A conditional
// without an `else` keeps the plain discard.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val x: Int)

fun make(): Id = Id(1)

inline fun Id.keep(block: () -> Unit): Id {
    block()
    return this
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wide(val x: Long)

fun makeWide(): Wide = Wide(1L)

fun compute(): Int = 1

var log = ""

fun plain(c: Boolean) {
    if (c) { make() } else { log += "x" }
}

fun inlined(c: Boolean) {
    if (c) { make().keep { log += "k" } } else { log += "x" }
}

fun result(c: Boolean) {
    if (c) { runCatching { compute() }.onFailure { log += "f" } } else { log += "x" }
}

fun whenForm(c: Int) {
    when (c) {
        1 -> runCatching { compute() }.onSuccess { log += "s" }
        else -> log += "x"
    }
}

fun noElse(c: Boolean) {
    if (c) { runCatching { compute() }.onFailure { log += "f" } }
}

// Both branches the same value class: the join keeps the carrier and drops it unboxed.
fun sameClass(c: Boolean) {
    if (c) make() else make()
}

fun sameWideClass(c: Boolean) {
    if (c) makeWide() else makeWide()
}

fun box(): String {
    sameClass(true); sameClass(false)
    sameWideClass(true); sameWideClass(false)
    plain(true); plain(false)
    inlined(true); inlined(false)
    result(true); result(false)
    whenForm(1); whenForm(2)
    noElse(true)
    return if (log == "xkxxsx") "OK" else log
}
