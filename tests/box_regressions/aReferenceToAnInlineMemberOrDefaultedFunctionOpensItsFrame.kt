inline fun <T, R> pass(x: T, f: (T) -> R): R = f(x)

class Width(val length: Int) {
    inline fun plus(n: Int) = length + n
    inline fun scaled(n: Int, by: Int = 3) = (length + n) * by
}

object Same {
    inline fun of(x: Int) = x
}

inline fun two(a: Int, b: Int = 2) = a + b

fun member(w: Width): Int = pass(1, w::plus)

fun memberOfObject(): Int = pass(1, Same::of)

fun memberWithDefault(w: Width): Int = pass(1, w::scaled)

fun defaulted(): Int = pass(1, ::two)

fun letMember(w: Width): Int = 1.let(w::plus)

fun letDefaulted(): Int = 1.let(::two)

fun box(): String {
    val w = Width(4)
    val results = listOf(
        member(w),
        memberOfObject(),
        memberWithDefault(w),
        defaulted(),
        letMember(w),
        letDefaulted(),
    )
    return if (results == listOf(5, 1, 15, 3, 5, 3)) "OK" else results.toString()
}
