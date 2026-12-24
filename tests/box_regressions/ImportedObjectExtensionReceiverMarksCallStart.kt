import Tools.suffixed

class Name(val value: String)

object Tools {
    fun Name.suffixed(count: Int): String = value + count
}

fun suffixedName(base: String): String =
    Name(base)
        .suffixed(2)

class Host(val tag: String) {
    fun String.attach(n: Int): String = tag + this + n

    fun implicitThis(arg: String): String =
        arg
            .attach(1)

    fun capturedThis(arg: String): String {
        val f = {
            arg
                .attach(2)
        }
        return f()
    }

    inner class Inner {
        fun outerThis(arg: String): String =
            arg
                .attach(3)
    }
}

fun scopedReceiver(h: Host, arg: String): String = with(h) {
    arg
        .attach(4)
}

fun explicitObject(base: String): String = with(Tools) {
    Name(base)
        .suffixed(5)
}

fun explicitQualifiedObject(base: String): String =
    Tools
        .run {
            Name(base)
                .suffixed(6)
        }

fun box(): String {
    val host = Host("H")
    if (suffixedName("a") != "a2") return "FAIL"
    if (host.implicitThis("b") != "Hb1") return "FAIL"
    if (host.capturedThis("c") != "Hc2") return "FAIL"
    if (host.Inner().outerThis("d") != "Hd3") return "FAIL"
    if (scopedReceiver(host, "e") != "He4") return "FAIL"
    if (explicitObject("f") != "f5") return "FAIL"
    if (explicitQualifiedObject("g") != "g6") return "FAIL"
    return "OK"
}
