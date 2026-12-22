// A member call that omits an inline function's default inlines the compiled `$default` stub with
// its mask, as kotlinc does, rather than expanding the template at the call.
class C {
    private val s = 5L

    private inline fun update(f: (Long) -> Long): Long = f(s)

    private inline fun take(step: Long, scale: Long = 1L): Long = update { it + step * scale }

    inline fun twice(value: Int, factor: Int = 2): Int = value * factor

    inline fun withLaterDefault(x: Int = later()): Int = x + 1

    inline fun later(): Int = 40

    inline fun withBlock(a: Int, block: () -> Int = { 3 }): Int = a + block()

    inline fun withNoinlineBlock(a: Int, noinline block: () -> Int = { 4 }): Int = a + block()

    fun skip(step: Long): Long = take(step)

    fun give(step: Long): Long = take(step, 3L)

    fun both(value: Int): Int = twice(value) + twice(value, 3)

    fun blocks(): Int = withBlock(1) + withBlock(1) { 10 } + withNoinlineBlock(1) + withNoinlineBlock(1) { 20 }
}

fun box(): String {
    val c = C()
    if (c.skip(2L) != 7L) return "FAIL skip"
    if (c.give(2L) != 11L) return "FAIL give"
    if (c.both(4) != 20) return "FAIL both"
    if (c.withLaterDefault() != 41) return "FAIL later"
    if (c.blocks() != 4 + 11 + 5 + 21) return "FAIL blocks"
    return "OK"
}
