fun viaPlus(): Boolean = (null + "x") != "nullx"
fun viaTrailingNull(): Boolean = ("a" + null) != "anull"
fun viaTemplate(): Boolean = "${null}x" != "nullx"
fun viaToString(): Boolean = (null.toString() + "x") != "nullx"
fun viaChain(): Boolean = (null + "x" + "y") != "nullxy"
fun viaNestedTemplate(): Boolean = ("${null}" + "x") != "nullx"
fun foldedNumber(): Boolean = "${1}x" != "1x"

fun box(): String {
    if (viaPlus()) return "plus"
    if (viaTrailingNull()) return "trailing null"
    if (viaTemplate()) return "template"
    if (viaToString()) return "toString"
    if (viaChain()) return "chain"
    if (viaNestedTemplate()) return "nested template"
    if (foldedNumber()) return "number"
    return "OK"
}
