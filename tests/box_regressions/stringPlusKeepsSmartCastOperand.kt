class Holder(val any: Any) {
    fun member(): String = if (any is String) "m" + any else "fail"
    fun qualified(other: Holder): String = if (other.any is String) "q" + other.any else "fail"
}

fun d(x: Any, s: String): String { var r = s; if (x is String) { r += x }; return r }
fun e(x: Any?, s: String): String { if (x is String) { return s + x + x }; return "" }
fun i(x: Any, s: String): String { if (x is Int) { return s + x + x }; return "" }
fun c(x: Any, s: String): String { if (x is Char) { return s + x + x }; return "" }
fun cs(x: Any, s: String): String { if (x is CharSequence) { return s + x + x }; return "" }
fun t(x: Any, s: String): String { if (x is String) { return "$s$x" + "${x}" }; return "" }
fun box(): String {
    val h = Holder("h")
    val r = d("a", "o") + e("b", "") + i(1, "") + c('c', "") + cs("s", "") + t("t", "") + h.member() + h.qualified(h)
    return if (r == "oabb11ccsstt" + "mhqh") "OK" else r
}
