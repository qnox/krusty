private var consumed = ""

fun capture(f: () -> Unit) {
    f()
}

fun consumeAny(x: Any?) {
    consumed += "$x;"
}

fun retAny(): Any {
    var s: String = "a"
    capture { s = "b" }
    return s
}

fun testObjectRefCasts(initCs: CharSequence?, nextCs: CharSequence?): String {
    var s: String = "a"
    var sn: String? = "b"
    var cs: CharSequence? = initCs
    capture {
        s = "x"
        sn = "y"
        cs = nextCs
    }
    consumeAny(s)
    val a1 = sn as Any
    val a2 = cs as String?
    val a3 = if (cs is String) 1 else 0
    return "$a1$a2$a3"
}

fun box(): String {
    consumed = ""
    val r = retAny()
    val c = testObjectRefCasts("c", "z")
    return if (r == "b" && c == "yz1" && consumed == "x;") {
        "OK"
    } else {
        "fail: r=$r c=$c consumed=$consumed"
    }
}
