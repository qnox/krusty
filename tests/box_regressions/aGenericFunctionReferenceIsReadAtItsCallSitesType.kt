// WITH_STDLIB
// A reference to a generic function returns what the call site substitutes, also where an inline
// function takes the reference and uses its result without the adapter's own return.
fun <T> plain(value: T) = value

inline fun <T> gen(value: T) = value

inline fun keep(use: (Int) -> Int): Int = use(2)

fun passedInline(): Int = 2.let(::gen) + 1

fun passed(): Int = 2.let(::plain) + 1

fun declared(): Int = keep(::plain) + 1

fun widened(): Long = 2L.let(::plain) + 1

fun run(): Int = 2.run(::plain) * 3

fun compared(): Boolean = 2.let(::plain) > 1 && 2.let(::plain) == 2

fun box(): String {
    val results = listOf(passedInline(), passed(), declared(), run())
    return if (results == listOf(3, 3, 3, 6) && widened() == 3L && compared()) "OK" else "FAIL: $results"
}
