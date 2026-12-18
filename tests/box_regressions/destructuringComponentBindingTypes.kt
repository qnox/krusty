data class DestructuredPair(val a: Int, val b: String)

fun ov(x: Any): String = "any:$x"
fun ov(x: Int): String = "int:$x"
fun ovCS(x: CharSequence): String = "cs:$x"
fun ovCS(x: String): String = "str:$x"
fun takeNullable(x: Int?): String = "opt:$x"

fun checkValCapturesAndOverloads(p: DestructuredPair): String {
    val (a: Any, b: CharSequence) = p
    val f: () -> Any = { a }
    val nested: () -> () -> Any = { { a } }
    fun loc(): Any = a
    class LocalReader {
        fun get(): Any = a
    }
    return "${ov(a)}|${ovCS(b)}|${f()}|${nested()()}|${loc()}|${LocalReader().get()}"
}

fun checkNullableAnnotation(p: DestructuredPair): String {
    val (a: Int?, b: String?) = p
    val f: () -> Int? = { a }
    val narrowed = if (a != null) a + 1 else 0
    return "${takeNullable(a)}|$b|${f()}|${a ?: 0}|${a == null}|${a?.toString()}|${a!!}|$narrowed"
}

fun checkMutableBinding(p: DestructuredPair): String {
    var (a: Any, b: CharSequence) = p
    a = "updated"
    return "$a:$b"
}

fun checkSmartCastAfterWiderAnnotation(p: DestructuredPair): Int {
    val (a: Any, b: CharSequence) = p
    val x = if (a is String) a.length else 0
    val y = if (b is String) b.length else 0
    return x + y
}

fun checkWithIndexLoops(): String {
    var acc = 0
    for ((i: Any, v: Int?) in listOf(10, 20).withIndex()) {
        acc += "${ov(i)}:$v".length
    }
    for ((i: Int?, v: Int?) in (0..2).withIndex()) {
        acc += "$i:$v".length
    }
    for ((i: Any, c: Any) in "ab".withIndex()) {
        acc += "$i:$c".length
    }
    for ((i: Any, v: Any) in intArrayOf(4, 5).withIndex()) {
        acc += "$i:$v".length
    }
    return acc.toString()
}

fun box(): String {
    val p = DestructuredPair(7, "hi")
    val r1 = checkValCapturesAndOverloads(p)
    if (r1 != "any:7|cs:hi|7|7|7|7") return "fail1: $r1"

    val r2 = checkNullableAnnotation(DestructuredPair(5, "ok"))
    if (r2 != "opt:5|ok|5|5|false|5|5|6") return "fail2: $r2"

    val r3 = checkMutableBinding(DestructuredPair(3, "no"))
    if (r3 != "updated:no") return "fail3: $r3"

    val r4 = checkSmartCastAfterWiderAnnotation(DestructuredPair(2, "yz"))
    if (r4 != 2) return "fail4: $r4"

    val r5 = checkWithIndexLoops()
    if (r5 != "37") return "fail5: $r5"

    val mapped = listOf(DestructuredPair(1, "x")).map { (a: Any, b: CharSequence) -> "${ov(a)}:$b" }
    if (mapped != listOf("any:1:x")) return "fail6: $mapped"

    val (u1: Any, u2: Any) = Pair(1u, 2uL)
    if ("$u1:$u2" != "1:2") return "fail7: $u1:$u2"

    val (na: Any?, nb: Any?) = Pair<String?, Int?>(null, null)
    if ("$na:$nb" != "null:null") return "fail8: $na:$nb"

    return "OK"
}
