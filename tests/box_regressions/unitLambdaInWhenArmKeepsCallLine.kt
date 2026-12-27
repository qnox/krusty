// A `when` arm that is an inlined call whose lambda ends in a `Unit` statement writes the call's
// line again before the `Unit` it yields, as kotlinc resets the line in effect after an inlined
// body.
fun returned(flag: Boolean): Any {
    var c = 0
    return when {
        flag -> run { c = 1 }
        else -> "x"
    }
}

fun declared(flag: Boolean): Any {
    var c = 0
    val v: Any =
        when {
            flag -> run { c = 1 }
            else -> "x"
        }
    return v
}

fun box(): String {
    if (returned(true) != Unit || returned(false) != "x") return "returned"
    if (declared(true) != Unit || declared(false) != "x") return "declared"
    return "OK"
}
