// An `if`, `when` or `try` that a declaration expects as a nullable primitive has that type, so each
// branch produces the boxed value. A lambda's result and an elvis keep their own primitive type.
fun <T> make(block: () -> T): T = block()

fun fromIf(c: Boolean, x: Int): Int? = if (c) x else 0

fun fromWhen(c: Int, x: Long): Long? = when (c) {
    0 -> x
    else -> 1L
}

fun fromTry(x: Int): Int? = try {
    x
} finally {
}

fun fromCatch(x: Int): Int? = try {
    x
} catch (e: Exception) {
    0
}

fun toLocal(c: Boolean, x: Char): Char? {
    val y: Char? = if (c) x else 'a'
    return y
}

fun fromElvis(a: Int?, x: Int): Int? = a ?: x

fun generic(c: Boolean, x: Int): Int? = make { if (c) x else 0 }

fun box(): String {
    val sum = fromIf(true, 1)!! + fromTry(1)!! + fromCatch(1)!! + fromElvis(null, 1)!! +
        generic(true, 1)!!
    return if (sum == 5 && fromWhen(1, 0L) == 1L && toLocal(false, 'b') == 'a') "OK" else "fail"
}
