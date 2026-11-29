// An inlined `with` whose argument is a plain local or parameter loads it with no line: the call's
// line starts at the store of the lambda receiver that follows.
fun viaParameter(s: String, scale: Int): Int {
    return with(scale) { s.length + this }
}

fun viaLocal(s: String, scale: Int): Int {
    val local = scale
    return with(local) { s.length + this }
}

fun viaLiteral(s: String): Int {
    return with(2) { s.length + this }
}

fun box(): String {
    if (viaParameter("ab", 3) != 5) return "parameter"
    if (viaLocal("ab", 4) != 6) return "local"
    if (viaLiteral("ab") != 4) return "literal"
    return "OK"
}
