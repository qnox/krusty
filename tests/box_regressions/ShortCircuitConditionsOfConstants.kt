// WITH_STDLIB
// `&&` and `||` over constants, and over negations, in conditions that decide an `if`.
val log = StringBuilder()

fun yes(name: String): Boolean {
    log.append(name)
    return true
}

fun box(): String {
    if (!(true && true)) return "and of constants"
    if (false || false) return "or of constants"
    if (yes("a") && false) return "and false"
    if (!(yes("b") || true)) return "or true"
    if (false && yes("x")) return "false and"
    if (true || yes("y")) { } else return "true or"
    if (!yes("c") || !(false || yes("d"))) return "negated"
    if (log.toString() != "abcd") return "order $log"
    return "OK"
}
