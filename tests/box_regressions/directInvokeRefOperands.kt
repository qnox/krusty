class Outer(val o: String) {
    inner class Inner(val k: String) {
        fun res() = o + k
    }

    fun bar(k: String) = o + k
}

fun make(s: String): String = s

fun foo2(a: String, b: String): String = a + b

fun boundInnerConst(): String = (Outer("O")::Inner).invoke("K").res()

fun boundInnerCall(): String = (Outer("O")::Inner).invoke(make("K")).res()

fun unboundInnerConst(): String = (Outer::Inner).invoke(Outer("O"), "K").res()

fun unboundInnerCall(): String = (Outer::Inner).invoke(Outer("O"), make("K")).res()

fun boundMemberConst(): String = (Outer("O")::bar).invoke("K")

fun boundMemberCall(): String = (Outer("O")::bar).invoke(make("K"))

fun callCall(): String = (::foo2).invoke(make("O"), make("K"))

fun callConst(): String = (::foo2).invoke(make("O"), "K")

fun constCall(): String = (::foo2).invoke("O", make("K"))

fun valCall(v: String): String = (::foo2).invoke(v, make("K"))

fun callVal(v: String): String = (::foo2).invoke(make("O"), v)

fun varFirst(): String {
    var x = "O"
    return (::foo2).invoke(x, run { x = "X"; "K" })
}

fun varSecond(): String {
    var x = "K"
    return (::foo2).invoke(make("O"), x)
}

fun boundVarReceiver(): String {
    var o = Outer("O")
    return (o::bar).invoke(run { o = Outer("X"); "K" })
}

fun multiLineConstCall(): String =
    (::foo2).invoke(
        "O",
        make("K")
    )

fun multiLineCallConst(): String =
    (::foo2).invoke(
        make("O"),
        "K"
    )

fun multiLineConstConst(): String =
    (::foo2).invoke(
        "O",
        "K"
    )

fun sumArrays(a: IntArray, b: IntArray): Int = a.size + b.size

fun arrayFactoryArgs(): Int = (::sumArrays).invoke(intArrayOf(1, 2), intArrayOf(3, 4))

fun sumVararg(vararg xs: Int): Int = xs.sum()

fun varargArrayFactory(): Int = (::sumVararg)(intArrayOf(1, 2))

fun box(): String {
    if (boundInnerConst() != "OK") return "fail1"
    if (boundInnerCall() != "OK") return "fail2"
    if (unboundInnerConst() != "OK") return "fail3"
    if (unboundInnerCall() != "OK") return "fail4"
    if (boundMemberConst() != "OK") return "fail5"
    if (boundMemberCall() != "OK") return "fail6"
    if (callCall() != "OK") return "fail7"
    if (callConst() != "OK") return "fail8"
    if (constCall() != "OK") return "fail9"
    if (valCall("O") != "OK") return "fail10"
    if (callVal("K") != "OK") return "fail11"
    if (varFirst() != "OK") return "fail12"
    if (varSecond() != "OK") return "fail13"
    if (boundVarReceiver() != "OK") return "fail14"
    if (multiLineConstCall() != "OK") return "fail15"
    if (multiLineCallConst() != "OK") return "fail16"
    if (multiLineConstConst() != "OK") return "fail17"
    if (arrayFactoryArgs() != 4) return "fail18"
    if (varargArrayFactory() != 3) return "fail19"
    return "OK"
}
