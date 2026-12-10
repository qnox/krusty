// WITH_STDLIB
fun sum(vararg values: Int): Int = values.sum()
fun count(vararg values: String): Int = values.size

fun primitive(flag: Boolean): Int = sum(*(if (flag) intArrayOf(7) else intArrayOf(4, 5)))
fun reference(flag: Boolean): Int = count(*(if (flag) arrayOf("a") else arrayOf("b", "c")))

fun box(): String {
    if (primitive(true) != 7 || primitive(false) != 9) return "primitive"
    if (reference(true) != 1 || reference(false) != 2) return "reference"
    return "OK"
}
