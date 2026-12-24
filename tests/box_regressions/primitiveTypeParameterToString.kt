// WITH_STDLIB

private fun <T : Int> intParamToString(x: T): String = x.toString()
private fun <T : Long> longParamToString(x: T): String = x.toString()
private fun <T : Boolean> boolParamToString(x: T): String = x.toString()
private fun <T : Char> charParamToString(x: T): String = x.toString()
private fun <T : Double> doubleParamToString(x: T): String = x.toString()
private fun <T : Float> floatParamToString(x: T): String = x.toString()
private fun <T : Byte> byteParamToString(x: T): String = x.toString()
private fun <T : Short> shortParamToString(x: T): String = x.toString()
private fun <T : U, U : Int> chainedBoundToString(x: T): String = x.toString()

private class GBox<T : Int>(val x: T) {
    fun member(): String = x.toString()
}

OPTIONAL_JVM_INLINE_ANNOTATION
private value class VBox<T : Int>(val x: T) {
    override fun toString(): String = x.toString()
    fun other(): String = x.toString()
}

private fun <T : Int> nullableParamBranch(x: T?): String = if (x != null) x.toString() else ""

private fun <T : Int> nullableParamEarlyReturn(x: T?): String {
    if (x == null) return ""
    return x.toString()
}

private fun <T : Int> insideInlineLambda(x: T): String = x.let { it.toString() }

private fun <T : Int> localPrimitiveCopy(x: T): String {
    val y: Int = x
    return y.toString()
}

private fun <T : Any> smartCastAnyBound(a: Any, b: T): String {
    val s1 = if (a is Int) a.toString() else ""
    val s2 = if (b is Int) b.toString() else ""
    return "$s1:$s2"
}

private fun <T : Int> templatesAndNullable(x: T, y: T?): String =
    "$x|v=${x.toString()}|${x.toString()}|${y.toString()}"

fun box(): String {
    if (intParamToString(42) != "42") return "fail int"
    if (longParamToString(42L) != "42") return "fail long"
    if (boolParamToString(true) != "true") return "fail bool"
    if (charParamToString('k') != "k") return "fail char"
    if (doubleParamToString(1.5) != "1.5") return "fail double"
    if (floatParamToString(2.5f) != "2.5") return "fail float"
    if (byteParamToString(7.toByte()) != "7") return "fail byte"
    if (shortParamToString(9.toShort()) != "9") return "fail short"
    if (chainedBoundToString(11) != "11") return "fail chained"
    if (GBox(12).member() != "12") return "fail gbox"
    val vbox = VBox(13)
    if (vbox.toString() != "13" || vbox.other() != "13") return "fail vbox"
    if (nullableParamBranch(14) != "14" || nullableParamBranch(null) != "") return "fail nbranch"
    if (nullableParamEarlyReturn(15) != "15" || nullableParamEarlyReturn(null) != "") return "fail nearly"
    if (insideInlineLambda(16) != "16") return "fail inline"
    if (localPrimitiveCopy(17) != "17") return "fail copy"
    if (smartCastAnyBound(18, 19) != "18:19" || smartCastAnyBound("a", "b") != ":") return "fail smart"
    if (templatesAndNullable(20, null) != "20|v=20|20|null") return "fail tmpl"
    return "OK"
}
