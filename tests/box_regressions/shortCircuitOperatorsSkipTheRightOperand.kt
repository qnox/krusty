// The right operand runs only when the left one does not decide the result.

var log = ""

fun t(name: String, value: Boolean): Boolean {
    log += name
    return value
}

fun box(): String {
    if (t("a", false) && t("b", true)) return "FAIL and"
    if (!(t("c", true) || t("d", true))) return "FAIL or"
    val v = t("e", true) && t("f", false)
    if (v) return "FAIL value"
    val w = t("g", false) || t("h", true)
    if (!w) return "FAIL value or"
    var n = 0
    while (t("i", n < 2) && t("j", true)) n++
    return if (log == "acefghijiji") "OK" else "FAIL log: " + log
}
