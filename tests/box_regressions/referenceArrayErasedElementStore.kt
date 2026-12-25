// WITH_STDLIB

private var LOG = ""

fun trace(tag: String) {
    LOG += "$tag;"
}

fun pullLog(): String {
    val s = LOG
    LOG = ""
    return s
}

fun <T> fizz(x: T): T {
    trace("fizz($x)")
    return x
}

inline fun <T> buzz(x: T): T {
    trace("buzz($x)")
    return x
}

fun <T> sink(vararg xs: T): String {
    trace("sink(${xs.size})")
    return xs.joinToString(",")
}

fun packInt(): Array<Int> = arrayOf(1, fizz(2))

fun packInlineInt(): Array<Int> = arrayOf(1, buzz(2))

fun packUInt(): Array<UInt> = arrayOf(1U, fizz(2U))

fun packString(): Array<String> = arrayOf("a", fizz("b"))

fun packLambda(f: () -> Int): Array<Int> = arrayOf(1, f())

fun packRetained(a: Array<Int>): Array<Int> = arrayOf(a[0], fizz(2))

fun writeElements(
    ints: Array<Int>,
    strs: Array<String>,
    uints: Array<UInt>,
    f: () -> Int,
) {
    ints[0] = fizz(3)
    ints[1] = f()
    strs[0] = fizz("c")
    uints[0] = fizz(4U)
}

fun spreadInt(xs: Array<Int>): String = sink(1, *xs, fizz(2))

fun smartCastPack(x: Any): Array<String> = if (x is String) arrayOf(x) else emptyArray()

fun smartCastSet(a: Array<String>, x: Any) {
    if (x is String) {
        a[0] = x
    }
}

fun nestedSpread(xs: Array<String>): Array<Array<String>> = arrayOf(arrayOf(*xs))

fun box(): String {
    val p1 = packInt()
    val p2 = packInlineInt()
    val p3 = packUInt()
    val p4 = packString()
    val p5 = packLambda {
        trace("fn")
        7
    }
    val p6 = packRetained(p1)
    if (p1.toList() != listOf(1, 2)) return "fail-p1:${p1.toList()}"
    if (p2.toList() != listOf(1, 2)) return "fail-p2:${p2.toList()}"
    if (p3.toList() != listOf(1U, 2U)) return "fail-p3:${p3.toList()}"
    if (p4.toList() != listOf("a", "b")) return "fail-p4:${p4.toList()}"
    if (p5.toList() != listOf(1, 7)) return "fail-p5:${p5.toList()}"
    if (p6.toList() != listOf(1, 2)) return "fail-p6:${p6.toList()}"

    writeElements(p1, p4, p3) {
        trace("wfn")
        9
    }
    if (p1.toList() != listOf(3, 9)) return "fail-w1:${p1.toList()}"
    if (p4.toList() != listOf("c", "b")) return "fail-w4:${p4.toList()}"
    if (p3.toList() != listOf(4U, 2U)) return "fail-w3:${p3.toList()}"

    val s = spreadInt(p1)
    if (s != "1,3,9,2") return "fail-spread:$s"

    val sc = smartCastPack("ok")
    if (sc.toList() != listOf("ok")) return "fail-sc:${sc.toList()}"
    smartCastSet(sc, "updated")
    if (sc.toList() != listOf("updated")) return "fail-scset:${sc.toList()}"

    val nested = nestedSpread(arrayOf("x", "y"))
    if (nested.size != 1 || nested[0].toList() != listOf("x", "y")) return "fail-nested"

    val log = pullLog()
    val expected = "fizz(2);buzz(2);fizz(2);fizz(b);fn;fizz(2);fizz(3);wfn;fizz(c);fizz(4);fizz(2);sink(4);"
    if (log != expected) return "fail-log:$log"

    return "OK"
}
