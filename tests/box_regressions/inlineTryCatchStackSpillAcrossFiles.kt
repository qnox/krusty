// A `try` expression is the second argument of a call inside an inline function of one file,
// expanded in another, so the first argument is already on the stack when the `try` begins.
// FILE: Lib.kt
fun half(number: Int): Int =
    if (number % 2 == 0) number / 2 else throw IllegalStateException("odd")

inline fun <R> halved(label: String, number: Int, use: (String, Int) -> R): R =
    use(label, try { half(number) } catch (e: IllegalStateException) { -1 })

// FILE: Main.kt
fun box(): String {
    val odd = halved("odd", 7) { label, value -> label + value }
    if (odd != "odd-1") return "Fail odd: $odd"
    return halved("O", 14) { label, value -> if (value == 7) label + "K" else "Fail even: $value" }
}
