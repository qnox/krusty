fun anyOrLower(s: String, n: String): Boolean =
    s.length == 1 ||
        s
            .lowercase() == n

fun ifOrLower(s: String, n: String): Boolean {
    if (s.length == 1 ||
        s
            .lowercase() == n) return true
    return false
}

fun bothLower(s: String, n: String): Boolean =
    s.length == 1 &&
        s
            .lowercase() == n

fun box(): String {
    if (!anyOrLower("A", "a")) return "fail anyOrLower"
    if (anyOrLower("AB", "c")) return "fail anyOrLower no match"
    if (!ifOrLower("AB", "ab")) return "fail ifOrLower"
    if (!bothLower("A", "a")) return "fail bothLower"
    if (bothLower("AB", "ab")) return "fail bothLower length"
    return "OK"
}
