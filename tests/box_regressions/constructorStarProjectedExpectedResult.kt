class Req<P, out R>(val p: P, val f: (P) -> R) {
    fun r(): R = f(p)
}

fun <T> idF(): (T) -> T = { it }

fun box(): String {
    // The star slot is inferred from the arguments; the expected `String` still fixes `R`.
    val r: Req<*, String> = Req("s", idF())
    if (r.r() != "s") return "star"
    return "OK"
}
