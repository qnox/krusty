fun f(a: Boolean, b: Boolean): Boolean = a && b

fun box(): String {
    val a = 1; val b = 2; val c = 4; val d = 3
    if (!(a < b && c > d)) return "and"
    val x = a < b
    val y = c > d
    if (!(x && y)) return "split"
    if (!f((a < b), (c > d))) return "grouped"
    return "OK"
}
