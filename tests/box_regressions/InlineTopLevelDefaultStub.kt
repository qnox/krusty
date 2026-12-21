// A top-level inline function whose call omits a default inlines the compiled `$default` stub
// with its mask, as kotlinc does, rather than expanding the template at the call.
inline fun apply(base: Long, f: (Long) -> Long): Long = f(base)

inline fun take(step: Long, scale: Long = 1L): Long = apply(5L) { it + step * scale }

inline fun twice(value: Int, factor: Int = 2): Int = value * factor

inline fun withBlock(a: Int, block: () -> Int = { 3 }): Int = a + block()

fun blocks(): Int = withBlock(1) + withBlock(1) { 10 }

fun skip(step: Long): Long = take(step)

fun give(step: Long): Long = take(step, 3L)

fun box(): String {
    if (skip(2L) != 7L) return "FAIL skip"
    if (give(2L) != 11L) return "FAIL give"
    if (twice(4) + twice(4, 3) != 20) return "FAIL twice"
    if (blocks() != 4 + 11) return "FAIL blocks"
    return "OK"
}
