// The stores still run where they are reached, and nothing reads them.

fun store(x: Boolean): Int {
    if (x) {
        val unused = 5
    }
    return 1
}
fun box(): String {
    if (store(true) != 1) return "true"
    return if (store(false) == 1) "OK" else "false"
}
