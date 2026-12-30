// WITH_STDLIB
// kotlinc before 2.5 returns from the adapter of an adapted reference, so an inline function that
// takes the adapter keeps that return's line and `nop`, whether it is declared in the program or
// in the standard library.
inline fun count(vararg values: Int): Int = values.size

inline fun pass(value: Int, count: (Int) -> Int): Int = count(value)

fun scoped(value: Int): Int = value.let(::count)

fun passed(value: Int): Int = pass(value, ::count)

fun box(): String = if (scoped(7) == 1 && passed(7) == 1) "OK" else "FAIL"
