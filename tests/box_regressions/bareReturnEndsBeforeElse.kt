var seen = ""

fun statement(x: Int) {
    if (x == 1) return else seen += "s$x;"
}

fun labelled(x: Int): Int {
    val f: (Int) -> Unit = s@{ if (it == 1) return@s else seen += "l$it;" }
    f(x)
    return x
}

fun entry(x: Int) {
    when (x) {
        1 -> return
        else -> seen += "w$x;"
    }
}

fun nested(x: Int, y: Int) {
    if (x == 1) return else if (y == 1) return@nested else seen += "n$x$y;"
}

fun box(): String {
    statement(1)
    statement(2)
    labelled(1)
    labelled(3)
    entry(1)
    entry(4)
    nested(1, 1)
    nested(2, 1)
    nested(2, 2)
    return if (seen == "s2;l3;w4;n22;") "OK" else seen
}
