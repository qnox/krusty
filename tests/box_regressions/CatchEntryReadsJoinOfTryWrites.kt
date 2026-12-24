fun afterTryCatch(): Int {
    var s: String?
    s = "Test"
    try {
        s = "Other"
    } catch (ex: Exception) {
    }
    return s.length
}

fun insideCatch(fail: Boolean): Int {
    var s: String? = null
    s = "abc"
    try {
        s = "abcdef"
        if (fail) throw IllegalStateException()
    } catch (ex: IllegalStateException) {
        return s.length
    }
    return -1
}

fun inFinally(fail: Boolean): Int {
    var s: String? = null
    s = "x"
    var seen = 0
    try {
        s = "xyz"
        if (fail) throw IllegalStateException()
    } catch (ex: IllegalStateException) {
    } finally {
        seen = s.length
    }
    return seen
}

fun box(): String {
    if (afterTryCatch() != 5) return "afterTryCatch"
    if (insideCatch(true) != 6) return "insideCatch"
    if (insideCatch(false) != -1) return "insideCatchNormal"
    if (inFinally(true) != 3) return "inFinally"
    return "OK"
}
