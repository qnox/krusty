// A `{` followed by a cast or a type test against a function type opens a block, although the
// type's `->` precedes the matching `}`.

fun apply(value: Any, flag: Boolean): Int {
    if (flag) {
        value as (Int) -> Int
        return value(1)
    }
    return 0
}

fun isBinary(value: Any): Boolean = run {
    value is Function2<*, *, *>
}

fun isUnary(value: Any, flag: Boolean): Boolean {
    var unary = false
    if (flag) {
        unary = value is Function1<*, *>
    }
    if (flag) {
        value as? (Int) -> Int
    }
    return unary
}

fun box(): String {
    val increment: (Int) -> Int = { it + 1 }
    // Backticked, the same spellings are ordinary parameter names.
    val successor = { `is`: Int -> `is` + 1 }
    val echo: (String) -> String = { `as` -> `as` }
    return if (successor(1) == 2 && echo("as") == "as" && apply(increment, true) == 2 && !isBinary(increment) && isUnary(increment, true)) {
        "OK"
    } else {
        "no"
    }
}
