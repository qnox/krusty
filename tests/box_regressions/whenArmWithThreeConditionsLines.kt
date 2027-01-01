// kotlinc joins the conditions of a `when` arm at the first condition's start offset, so the
// `||` it builds for three or more conditions marks that condition's line, not the `when`'s.
fun classify(value: Any): String {
    return when (value) {
        "x" -> "single"
        "p", "q", "r" ->
            "triple"
        1, 2, 3, 4 -> "numbers"
        else -> "other"
    }
}

fun box(): String {
    if (classify("x") != "single") return "Fail x"
    if (classify("r") != "triple") return "Fail r"
    if (classify(3) != "numbers") return "Fail 3"
    if (classify(9.0) != "other") return "Fail other"
    return "OK"
}
