// MODULE: lib
// A library body writes each string concatenation as the source spelled it, as kotlinc's IR
// records it before flattening: a nullable receiver's `+` is the `String?` extension, an explicit
// `plus` call has no operator origin, an addition of literals is one folded constant, a
// template's neighbouring literals are one constant beside its other constants, and an
// `Any?.toString()` operand stays a call. Inline bodies keep the same forms.
fun concat(left: String?, right: String?): String = left + right

fun chained(left: String?): String = left + "a" + "b"

fun explicit(left: String, right: Int): String = left.plus(right)

fun explicitNullable(left: String?, right: Int): String = left.plus(right)

fun mixed(a: Int): String = "a" + 1 + a + 'c'

fun folded(a: Int): String = "a" + "b" + "c" + a

fun templated(a: Int): String = "x${"y"}z${1}$a"

fun nested(a: Int): String = "${"p$a"}q"

fun shown(a: Any?): String = "v=" + a.toString()

inline fun describe(value: Int): String = "prefix" + "suffix" + value

inline fun joinedNullable(left: String?, right: Any?): String = left + right + right.toString()

// MODULE: main(lib)
fun box(): String {
    if (concat(null, "x") != "nullx") return "concat"
    if (chained(null) != "nullab") return "chained"
    if (explicit("a", 1) != "a1") return "explicit"
    if (explicitNullable(null, 2) != "null2") return "explicit nullable"
    if (mixed(5) != "a15c") return "mixed: ${mixed(5)}"
    if (folded(4) != "abc4") return "folded"
    if (templated(7) != "xyz17") return "templated: ${templated(7)}"
    if (nested(2) != "p2q") return "nested"
    if (shown(null) != "v=null" || shown(8) != "v=8") return "shown"
    if (describe(9) != "prefixsuffix9") return "describe"
    if (joinedNullable(null, null) != "nullnullnull") return "joined nullable"
    return "OK"
}
