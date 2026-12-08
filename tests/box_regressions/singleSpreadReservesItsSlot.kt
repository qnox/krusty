// WITH_STDLIB
fun picked(vararg xs: Int) = xs.sum()
fun words(vararg xs: String) = xs.joinToString("")
fun unsigned(vararg xs: UInt) = xs.sum()

fun primitive(x: Int): Int = picked(*run { val y = x + 1; intArrayOf(y, x) })
fun reference(x: String): String = words(*run { val y = x + "!"; arrayOf(y, x) })
fun adapted(x: UInt): UInt = (::unsigned)(uintArrayOf(x, x))

fun box(): String {
    if (primitive(5) != 11) return "primitive"
    if (reference("x") != "x!x") return "reference"
    if (adapted(3u) != 6u) return "adapted"
    return "OK"
}
